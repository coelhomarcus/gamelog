//! "Jogos Zerados": every finished playthrough, grouped by the year it ended.

use std::{cmp::Reverse, collections::HashMap};

use chrono::{Datelike, Local, NaiveDate};
use gamelog_shared::{FinishedEntry, Game};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Route},
    theme::{self, color},
    views::{
        finished_form::FinishedForm,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{
        Backdrop, aspect_ratio, backdrop, chip, empty_state, layout_toggle, no_art, page_header,
        placeholder, scroll_area, sort_menu, stars, tag, toolbar,
    },
};

const BANNER_MIN_HEIGHT: Pixels = px(260.);
const BANNER_MAX_HEIGHT: Pixels = px(340.);
const BANNER_RADIUS: Pixels = px(14.);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    #[default]
    Date,
    Rating,
    Title,
}

const SORTS: [(Sort, &str); 3] = [
    (Sort::Date, "Mais recentes"),
    (Sort::Rating, "Maior nota"),
    (Sort::Title, "Título"),
];

#[derive(Default)]
pub struct FinishedView {
    system: Option<SharedString>,
    sort: Sort,
    scroll: ScrollHandle,
}

struct Playthrough {
    finished_on: Option<NaiveDate>,
    rating: Option<u8>,
    tile: Tile,
}

impl FinishedView {
    fn playthroughs(&self, cx: &App) -> Vec<Playthrough> {
        let state = AppState::get(cx);
        let games = state.games_by_id();
        // The library comes with the latest finish first, so count from the end.
        let mut times: HashMap<i64, usize> = HashMap::new();
        let mut time_of: HashMap<i64, usize> = HashMap::new();
        for entry in state.library.finished.iter().rev() {
            let time = times.entry(entry.data.game_id).or_default();
            *time += 1;
            time_of.insert(entry.id, *time);
        }
        let mut found: Vec<Playthrough> = state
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
                Some(Playthrough {
                    finished_on: entry.data.finished_on,
                    rating: entry.data.rating,
                    tile: Tile::finished(entry, game, time_of[&entry.id]),
                })
            })
            .collect();
        match self.sort {
            Sort::Date => {}
            Sort::Rating => found.sort_by_key(|entry| Reverse(entry.rating)),
            Sort::Title => found.sort_by_key(|entry| format::fold(&entry.tile.title)),
        }
        found
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let systems = AppState::get(cx).known_systems();
        h_flex()
            .flex_wrap()
            .gap_2()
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
            }))
    }
}

impl Render for FinishedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let total = AppState::get(cx).library.finished.len();
        let found = self.playthroughs(cx);

        let body = if found.is_empty() {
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
            let banner = (self.system.is_none() && self.sort == Sort::Date)
                .then(|| banner(tiles::content_width(window), cx))
                .flatten();
            let groups: Vec<Div> = if self.sort == Sort::Date {
                group_by_year(found)
                    .into_iter()
                    .map(|(year, tiles)| {
                        v_flex()
                            .flex_none()
                            .gap_4()
                            .child(year_heading(year, tiles.len()))
                            .child(tiles::render(tiles, window, cx))
                    })
                    .collect()
            } else {
                let tiles = found.into_iter().map(|entry| entry.tile).collect();
                vec![tiles::render(tiles, window, cx)]
            };
            let content = v_flex()
                .px(PAGE_PADDING)
                .gap_8()
                .pb_8()
                .children(banner)
                .children(groups);
            scroll_area("finished-scroll", &self.scroll, content).into_any_element()
        };

        let view = cx.entity().downgrade();
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(
                    "Jogos Zerados",
                    format::count(total, "jogo terminado", "jogos terminados"),
                )
                .px(PAGE_PADDING)
                .child(
                    Button::new("add-finished")
                        .primary()
                        .icon(IconName::Plus)
                        .label("Registrar zerado")
                        .on_click(|_, window, cx| FinishedForm::open_new(None, window, cx)),
                ),
            )
            .child(
                toolbar(
                    self.filters(cx),
                    h_flex()
                        .gap_2()
                        .child(sort_menu(&SORTS, self.sort, move |sort, cx| {
                            view.update(cx, |view, cx| {
                                view.sort = sort;
                                cx.notify();
                            })
                            .ok();
                        }))
                        .child(layout_toggle(cx)),
                )
                .px(PAGE_PADDING),
            )
            .child(body)
    }
}

/// The last finished game next to its own art, with the totals.
fn banner(width: Pixels, cx: &mut App) -> Option<impl IntoElement + use<>> {
    let state = AppState::get(cx);
    let entry: FinishedEntry = state.library.finished.first()?.clone();
    let game: Game = state.game(entry.data.game_id)?.clone();
    let this_year = Local::now().year();
    let in_year = state
        .library
        .finished
        .iter()
        .filter(|entry| {
            entry
                .data
                .finished_on
                .is_some_and(|date| date.year() == this_year)
        })
        .count();
    let playing = state.count_with_status(gamelog_shared::GameStatus::Playing);
    let numbers = [
        (state.library.finished.len(), "zerados".to_owned()),
        (in_year, format!("em {this_year}")),
        (playing, "jogando agora".to_owned()),
    ];

    let dark = color(theme::SURFACE);
    let (height, art) =
        match backdrop(&game.data, cx) {
            // Banners come in many proportions. The height follows the art and, when that is not
            // enough, the art takes only part of the width: it is never cropped to fill a strip.
            Some(Backdrop::Banner(image)) => {
                let ratio = aspect_ratio(&image);
                let height = (width / ratio).clamp(BANNER_MIN_HEIGHT, BANNER_MAX_HEIGHT);
                let art_width = (height * ratio).min(width);
                let art = div()
                    .absolute()
                    .top_0()
                    .right_0()
                    .w(art_width)
                    .h_full()
                    .child(
                        img(image)
                            .size_full()
                            .when(art_width < width, |this| this.rounded_r(BANNER_RADIUS))
                            .when(art_width >= width, |this| this.rounded(BANNER_RADIUS))
                            .object_fit(ObjectFit::Cover),
                    )
                    // Melts the edge of the art into the side that has the text.
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .when(art_width >= width, |this| this.rounded_l(BANNER_RADIUS))
                            .bg(linear_gradient(
                                90.,
                                linear_color_stop(dark, 0.),
                                linear_color_stop(dark.opacity(0.), 0.6),
                            )),
                    );
                (height, Some(art))
            }
            Some(Backdrop::Blur(image)) => {
                let art =
                    div()
                        .absolute()
                        .inset_0()
                        .child(
                            img(image)
                                .size_full()
                                .rounded(BANNER_RADIUS)
                                .object_fit(ObjectFit::Cover),
                        )
                        .child(div().absolute().inset_0().rounded(BANNER_RADIUS).bg(
                            linear_gradient(
                                90.,
                                linear_color_stop(dark.opacity(0.9), 0.),
                                linear_color_stop(dark.opacity(0.3), 1.),
                            ),
                        ));
                (BANNER_MIN_HEIGHT, Some(art))
            }
            Some(Backdrop::Loading) => (
                BANNER_MIN_HEIGHT,
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .child(placeholder().size_full().rounded(BANNER_RADIUS)),
                ),
            ),
            None => (BANNER_MIN_HEIGHT, None),
        };

    let heading = v_flex()
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(color(theme::ACCENT))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Último zerado"),
        )
        .child(
            div()
                .text_size(px(34.))
                .line_height(px(40.))
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .line_clamp(2)
                .child(game.data.title.clone()),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_3()
                .children(entry.data.finished_on.map(format::date))
                .children(format::duration(&entry.data).map(format::days))
                .children(entry.data.platform.clone().map(tag))
                .children(entry.data.rating.map(|rating| stars(rating, px(15.)))),
        );
    let totals = h_flex().gap_8().children(numbers.map(|(number, label)| {
        v_flex()
            .child(
                div()
                    .text_size(px(34.))
                    .line_height(px(40.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .child(number.to_string()),
            )
            .child(div().text_sm().child(label))
    }));

    let game_id = game.id;
    Some(
        div()
            .id("banner")
            .group("banner")
            .relative()
            .flex_none()
            .w_full()
            .h(height)
            .rounded(BANNER_RADIUS)
            .overflow_hidden()
            .map(|this| match art {
                Some(art) => this.bg(dark).child(art),
                None => this.bg(no_art()),
            })
            .cursor_pointer()
            .on_click(move |_, _, cx| AppState::navigate(Route::Game(game_id), cx))
            .child(
                v_flex()
                    .absolute()
                    .inset_0()
                    .p_6()
                    .justify_between()
                    .child(heading.max_w(width * 0.5))
                    .child(totals),
            )
            .child(
                div()
                    .id("outline")
                    .absolute()
                    .inset_0()
                    .rounded(BANNER_RADIUS)
                    .border_1()
                    .border_color(color(theme::BORDER))
                    .group_hover("banner", |this| this.border_color(color(theme::PRIMARY))),
            ),
    )
}

/// The input is already ordered, so equal years are neighbours.
fn group_by_year(entries: Vec<Playthrough>) -> Vec<(Option<i32>, Vec<Tile>)> {
    let mut groups: Vec<(Option<i32>, Vec<Tile>)> = Vec::new();
    for entry in entries {
        let year = entry.finished_on.map(|date| date.year());
        match groups.last_mut() {
            Some((current, group)) if *current == year => group.push(entry.tile),
            _ => groups.push((year, vec![entry.tile])),
        }
    }
    groups
}

fn year_heading(year: Option<i32>, count: usize) -> impl IntoElement {
    h_flex()
        .gap_3()
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .child(year.map_or_else(|| "Sem data".to_owned(), |year| year.to_string())),
        )
        .child(tag(count.to_string()))
        .child(div().flex_1().h(px(1.)).bg(color(theme::BORDER)))
}
