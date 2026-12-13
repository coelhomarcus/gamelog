//! "Jogos Zerados": every finished playthrough, grouped by the year it ended.

use std::{cmp::Reverse, collections::HashMap};

use chrono::{Datelike, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::AppState,
    theme::{self, color},
    views::{
        banner::Banner,
        finished_form::FinishedForm,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{
        chip, empty_state, layout_toggle, page_header, scroll_area, sort_menu, system_chip, tag,
        toolbar,
    },
};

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

pub struct FinishedView {
    banner: Entity<Banner>,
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
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            banner: cx.new(Banner::new),
            system: None,
            sort: Sort::default(),
            scroll: ScrollHandle::new(),
        }
    }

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
                system_chip(
                    SharedString::from(format!("system-{system}")),
                    &system,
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
                    "Adicione aqui o primeiro jogo que você zerou.",
                )
            } else {
                (
                    "Nada encontrado",
                    "Nenhum jogo zerado combina com esse filtro.",
                )
            };
            empty_state(IconName::Trophy, title, text).into_any_element()
        } else {
            let banner =
                (self.system.is_none() && self.sort == Sort::Date).then(|| self.banner.clone());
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
