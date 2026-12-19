//! Everything about one game.

use std::{
    rc::Rc,
    time::{Duration, Instant},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, FinishedEntry, Game, GameStatus, Platform, PlatformGame, Reviews, StorePrice,
};

use crate::{
    api::Subject,
    format,
    hint::Hint as _,
    state::{AppState, Presentation},
    theme::{self, TypeScale as _, color},
    views::{
        diary::{show_collection, show_genre},
        friends, manage,
    },
    widgets::{discount_badge, empty_state, fact_card, placeholder, system_tag, tag},
};

mod about;
mod achievements;
pub(crate) mod album;
pub(crate) mod banner;
mod diary;
mod facts;
mod history;
mod languages;
mod layout;
mod links;
mod news;
mod notes;
mod store_page;
mod time_to_beat;

use self::{
    about::{about_section, screenshots},
    achievements::{achievements_card, rarity_card},
    banner::Art,
    facts::{details, facts_of},
    history::history,
    layout::{Page, Room, arriving, section},
    news::news,
    time_to_beat::time_to_beat,
};

pub fn render(id: i64, window: &mut Window, cx: &mut App) -> AnyElement {
    let Some(game) = AppState::get(cx).game(id).cloned() else {
        return empty_state(
            IconName::Ghost,
            "Jogo não encontrado",
            "Ele pode ter sido removido do catálogo.",
        )
        .into_any_element();
    };
    // The glass of the page takes a little of the colour of its art, easing in when it is known.
    let tint = art_tint(&game, window, cx);
    let _tint = theme::ArtTint::enter(tint);
    let state = AppState::get(cx);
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
    let playstation_title = state.playstation_title_of(id);
    let showcase = match &presentation {
        Some(Presentation::Ready(showcase)) => Some(showcase.clone()),
        _ => None,
    };
    let reviews = showcase
        .as_ref()
        .and_then(|showcase| showcase.reviews.clone());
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
    let notes = notes::my_notes(id, &data.notes, room.text, window, cx);
    let shots = presentation
        .as_ref()
        .and_then(|entry| screenshots(subject.clone(), entry.clone(), room.text, cx));
    let mine = album::my_images(id, room.text, cx);
    let announced = news(steam_app, room.text, window, cx);
    let content = (showcase.as_ref())
        .and_then(|showcase| store_page::dlcs(id.to_string(), showcase, &accounts, window, cx));
    let computer =
        (showcase.as_ref()).and_then(|showcase| store_page::requirements(showcase, room.text));
    let languages = (showcase.as_ref())
        .and_then(|showcase| languages::languages(id.to_string(), showcase, window, cx));
    let about = vec![
        arriving("about", &subject, summary, window, cx),
        // The user's own come before what the stores show.
        arriving("album", &subject, mine, window, cx),
        arriving("screenshots", &subject, shots, window, cx),
        section(history(&game, finished.clone(), accounts.clone())),
        section(notes),
        arriving("dlcs", &subject, content, window, cx),
        arriving("requirements", &subject, computer, window, cx),
    ];
    let price = if price_pending {
        Some(price_placeholder().into_any_element())
    } else {
        price.map(|price| steam_price(price).into_any_element())
    };
    let rarity = achievements
        .as_ref()
        .and_then(|entry| rarity_card(entry, cx));
    let progress = achievements.and_then(|entry| {
        achievements_card(subject.clone(), data.title.clone(), entry, room.side, cx)
    });
    let cards = vec![
        ("price", price),
        ("achievements", progress.map(IntoElement::into_any_element)),
        ("rarity", rarity.map(IntoElement::into_any_element)),
        ("languages", languages.map(IntoElement::into_any_element)),
        ("time", Some(time_to_beat(&game, lookup).into_any_element())),
        (
            "reviews",
            reviews.map(|reviews| steam_reviews(reviews).into_any_element()),
        ),
        (
            "owners",
            friends::owners(steam_app, playstation_title.as_deref(), cx)
                .map(IntoElement::into_any_element),
        ),
        ("details", details(rows(&game, cx))),
        (
            "links",
            Some(links::links(&game, steam_app, &accounts).into_any_element()),
        ),
    ];
    // What IGDB has is key art and screenshots, good only until there is a banner.
    let (stand_in, hero) =
        (data.hero_url.clone()).map_or((None, None), |url| match url.contains("images.igdb.com") {
            true => (Some(url), None),
            false => (None, Some(url)),
        });
    let (shelved, managed) = (game.clone(), game.clone());
    let has_box = AppState::get(cx).box_of(id).is_some();
    if has_box {
        super::game_box::GameBox::preload(id, cx);
    }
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
        action: Box::new(move |cx| diary::action(&shelved, &finished, cx).into_any_element()),
        facts,
        case: has_box.then_some(id),
        items: Rc::new(move |menu, cx| manage::game_items(menu, &managed, cx)),
        about,
        feed: arriving("news", &subject, announced, window, cx),
        cards,
    }
    .render(room, window, cx)
}

/// The colour of the art of a game and how far it has eased in: of its cover, which is what the
/// game is known by, else of its banner.
fn art_tint(game: &Game, window: &mut Window, cx: &mut App) -> Option<(u32, f32)> {
    let target = if AppState::get(cx).config.plain_game_pages {
        None
    } else {
        let data = &game.data;
        let source = (data.cover_url.as_deref()).or(data.hero_url.as_deref());
        source.and_then(|url| crate::images::tint(url, cx))
    };
    let now = Instant::now();
    let time = crate::motion::duration(cx, crate::motion::TINT);
    // One for every game, so that going from one to another blends their colours. It goes with the
    // page, so coming back to it eases in again.
    let state = window.use_keyed_state("art-tint", cx, |_, _| Tint {
        from: None,
        to: None,
        started: now,
    });
    let (drawn, moving) = state.update(cx, |tint, _| {
        if tint.to != target {
            // From wherever it is now, so that a change halfway does not jump.
            tint.from = tint.at(tint.progress(now, time));
            tint.to = target;
            tint.started = now;
        }
        let t = tint.progress(now, time);
        (tint.at(t), t < 1.)
    });
    if moving {
        window.request_animation_frame();
    }
    drawn
}

/// The colour of the glass of the page easing from what it was to the colour of the art.
struct Tint {
    /// The colour, and how far in, when it began to change.
    from: Option<(u32, f32)>,
    to: Option<u32>,
    started: Instant,
}

impl Tint {
    fn progress(&self, now: Instant, time: Duration) -> f32 {
        if time.is_zero() {
            return 1.;
        }
        let elapsed = now.saturating_duration_since(self.started);
        crate::motion::ease(elapsed.as_secs_f32() / time.as_secs_f32())
    }

    /// What the glass takes `t` of the way through: one colour blends into the next, and a colour
    /// alone fades in or out.
    fn at(&self, t: f32) -> Option<(u32, f32)> {
        match (self.from, self.to) {
            (Some((from, amount)), Some(to)) => {
                Some((theme::blend_hex(from, to, t), amount + (1. - amount) * t))
            }
            (None, Some(to)) => Some((to, t)),
            (Some((from, amount)), None) => (t < 1.).then_some((from, amount * (1. - t))),
            (None, None) => None,
        }
    }
}

/// What the game is, for the card that says it.
fn rows(game: &Game, cx: &App) -> Vec<(&'static str, AnyElement)> {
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
                .hint("Ver no Backlog")
                .on_click(move |_, _, cx| show_genre(shown.clone(), cx))
        })
        .collect();
    // So do the collections it is in, to their games.
    let collections: Vec<_> = (AppState::get(cx).library.collections.iter())
        .filter(|collection| collection.game_ids.contains(&game.id))
        .map(|collection| {
            let id = collection.id;
            tag(collection.name.clone())
                .id(("collection", id as u64))
                .cursor_pointer()
                .hover(|this| this.text_color(color(theme::STRONG)))
                .hint("Ver a coleção no Backlog")
                .on_click(move |_, _, cx| show_collection(id, cx))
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
        (!collections.is_empty()).then(|| {
            let collections = h_flex().flex_wrap().gap_1p5().children(collections);
            ("Coleções", collections.into_any_element())
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub fn status_icon(status: GameStatus) -> IconName {
    match status {
        GameStatus::Playing => IconName::Play,
        GameStatus::Ongoing => IconName::Infinity,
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
