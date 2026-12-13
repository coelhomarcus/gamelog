//! "Jogos Zerados": every finished playthrough, grouped by the year it ended.

use chrono::{Datelike, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Route},
    theme::{self, color},
    views::finished_form::FinishedForm,
    widgets::{chip, cover_image, empty_state, page_header, rating_badge, tag},
};

const CARD_WIDTH: Pixels = px(148.);

#[derive(Default)]
pub struct FinishedView {
    system: Option<SharedString>,
}

/// What a card shows, copied out of the state so rendering can load images.
struct Card {
    entry_id: i64,
    game_id: i64,
    title: String,
    cover_url: Option<String>,
    cover_explicit: bool,
    finished_on: Option<NaiveDate>,
    system: Option<String>,
    rating: Option<u8>,
}

impl FinishedView {
    /// Cards in the order of the library: latest finish first.
    fn cards(&self, cx: &App) -> Vec<Card> {
        let state = AppState::get(cx);
        let games = state.games_by_id();
        state
            .library
            .finished
            .iter()
            .filter(|entry| {
                self.system
                    .as_ref()
                    .is_none_or(|system| entry.data.platform.as_deref() == Some(system.as_ref()))
            })
            .filter_map(|entry| {
                let game = games.get(&entry.data.game_id)?;
                Some(Card {
                    entry_id: entry.id,
                    game_id: game.id,
                    title: game.data.title.clone(),
                    cover_url: game.data.cover_url.clone(),
                    cover_explicit: game.data.cover_explicit,
                    finished_on: entry.data.finished_on,
                    system: entry.data.platform.clone(),
                    rating: entry.data.rating,
                })
            })
            .collect()
    }
}

impl Render for FinishedView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let total = state.library.finished.len();
        let systems = state.known_systems();
        let cards = self.cards(cx);

        let filters = h_flex()
            .flex_none()
            .gap_2()
            .flex_wrap()
            .child(
                chip("all-systems", "Todos", self.system.is_none()).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.system = None;
                        cx.notify();
                    },
                )),
            )
            .children(systems.into_iter().map(|system| {
                let selected = self.system.as_ref() == Some(&system);
                chip(
                    SharedString::from(format!("system-{system}")),
                    system.clone(),
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.system = (!selected).then(|| system.clone());
                    cx.notify();
                }))
            }));

        let body = if cards.is_empty() {
            let (title, text) = if total == 0 {
                (
                    "Nenhum jogo zerado ainda",
                    "Adicione um jogo aqui ou importe seu CSV em Configurações.",
                )
            } else {
                (
                    "Nada encontrado",
                    "Nenhum jogo zerado combina com esse filtro.",
                )
            };
            empty_state(IconName::Trophy, title, text).into_any_element()
        } else {
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .gap_8()
                .pb_8()
                .children(group_by_year(cards).into_iter().map(|(year, cards)| {
                    v_flex()
                        .flex_none()
                        .gap_4()
                        .child(year_heading(year, cards.len()))
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_start()
                                .gap_x_5()
                                .gap_y_6()
                                .children(cards.into_iter().map(|card| render_card(card, cx))),
                        )
                }))
                .into_any_element()
        };

        v_flex()
            .size_full()
            .pt_4()
            .px_8()
            .gap_5()
            .child(
                page_header(
                    "Jogos Zerados",
                    format::count(total, "jogo terminado", "jogos terminados"),
                )
                .child(
                    Button::new("add-finished")
                        .primary()
                        .icon(IconName::Plus)
                        .label("Adicionar zerado")
                        .on_click(|_, window, cx| FinishedForm::open_new(None, window, cx)),
                ),
            )
            .child(filters)
            .child(body)
    }
}

/// The input is already ordered, so equal years are neighbours.
fn group_by_year(cards: Vec<Card>) -> Vec<(Option<i32>, Vec<Card>)> {
    let mut groups: Vec<(Option<i32>, Vec<Card>)> = Vec::new();
    for card in cards {
        let year = card.finished_on.map(|date| date.year());
        match groups.last_mut() {
            Some((current, group)) if *current == year => group.push(card),
            _ => groups.push((year, vec![card])),
        }
    }
    groups
}

fn year_heading(year: Option<i32>, count: usize) -> impl IntoElement {
    h_flex()
        .gap_3()
        .items_center()
        .child(
            div()
                .text_size(px(20.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::AMBER))
                .child(year.map_or_else(|| "Sem data".to_owned(), |year| year.to_string())),
        )
        .child(
            div()
                .text_color(color(theme::MUTED))
                .child(format::count(count, "jogo", "jogos")),
        )
        .child(div().flex_1().h(px(1.)).bg(color(theme::BORDER)))
}

fn render_card(card: Card, cx: &mut App) -> impl IntoElement + use<> {
    let game_id = card.game_id;
    v_flex()
        .id(("finished", card.entry_id as u64))
        .group("card")
        .w(CARD_WIDTH)
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, _, cx| AppState::navigate(Route::Game(game_id), cx))
        .child(
            cover_image(
                &card.title,
                card.cover_url.as_deref(),
                card.cover_explicit,
                CARD_WIDTH,
                cx,
            )
            .group_hover("card", |this| this.opacity(0.82)),
        )
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .line_clamp(2)
                        .child(card.title),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .text_xs()
                        .text_color(color(theme::MUTED))
                        .children(card.finished_on.map(format::short_date))
                        .children(card.system.map(tag))
                        .children(card.rating.map(rating_badge)),
                ),
        )
}
