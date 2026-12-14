//! "Zerados": every time a game was finished, by the year it ended.

use std::{cmp::Reverse, collections::HashMap};

use chrono::Datelike as _;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game};

use crate::{
    format,
    nav::{Period, Route},
    state::AppState,
    views::tiles::{self, PAGE_PADDING, Tile},
    widgets::{
        choice, choices, empty_state, group_heading, layout_toggle, page_header, scroll_area,
        sort_menu, system_choice, toolbar,
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    /// The only one that shows the years.
    #[default]
    Finished,
    Rating,
    Title,
}

const SORTS: [(Sort, &str); 3] = [
    (Sort::Finished, "Zerados por último"),
    (Sort::Rating, "Maior nota"),
    (Sort::Title, "Título"),
];

/// Every playthrough with its game and its tile, the latest finish first.
pub fn latest(state: &AppState) -> impl Iterator<Item = (&FinishedEntry, &Game, Tile)> {
    let games = state.games_by_id();
    // The library comes with the latest finish first, so count from the end.
    let mut times: HashMap<i64, usize> = HashMap::new();
    let mut time_of: HashMap<i64, usize> = HashMap::new();
    for entry in state.library.finished.iter().rev() {
        let time = times.entry(entry.data.game_id).or_default();
        *time += 1;
        time_of.insert(entry.id, *time);
    }
    state.library.finished.iter().filter_map(move |entry| {
        let game = *games.get(&entry.data.game_id)?;
        Some((entry, game, Tile::finished(entry, game, time_of[&entry.id])))
    })
}

pub struct FinishedView {
    system: Option<SharedString>,
    sort: Sort,
    scroll: ScrollHandle,
    /// The period on screen, to start each one at its top.
    shown: Period,
}

impl FinishedView {
    pub fn new() -> Self {
        Self {
            system: None,
            sort: Sort::default(),
            scroll: ScrollHandle::new(),
            shown: Period::Every,
        }
    }

    fn choose_system(&mut self, system: Option<SharedString>, cx: &mut Context<Self>) {
        self.system = system;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    /// The systems the games of `period` were finished on.
    fn systems(&self, period: Period, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut counts: Vec<(SharedString, usize)> = Vec::new();
        for entry in &AppState::get(cx).library.finished {
            let Some(system) = &entry.data.platform else {
                continue;
            };
            if !period_of(entry).is_in(period) {
                continue;
            }
            match counts.iter_mut().find(|(other, _)| other == system) {
                Some((_, count)) => *count += 1,
                None => counts.push((system.clone().into(), 1)),
            }
        }
        // The one chosen stays, even in a year without any.
        if let Some(system) = &self.system
            && !counts.iter().any(|(other, _)| other == system)
        {
            counts.push((system.clone(), 0));
        }
        counts.sort_by_key(|(_, count)| Reverse(*count));
        let every = choice("every-system", "Todos os sistemas", self.system.is_none())
            .on_click(cx.listener(|this, _, _, cx| this.choose_system(None, cx)))
            .into_any_element();
        let systems = counts.into_iter().map(|(system, _)| {
            system_choice(
                SharedString::from(format!("system-{system}")),
                &system,
                system.clone(),
                self.system.as_ref() == Some(&system),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.choose_system(Some(system.clone()), cx);
            }))
            .into_any_element()
        });
        let options: Vec<AnyElement> = std::iter::once(every).chain(systems).collect();
        choices(options)
    }
}

/// The year an entry belongs to.
fn period_of(entry: &FinishedEntry) -> Period {
    (entry.data.finished_on).map_or(Period::Undated, |date| Period::Year(date.year()))
}

impl Period {
    fn is_in(self, shown: Self) -> bool {
        shown == Self::Every || shown == self
    }

    fn title(self) -> String {
        match self {
            Self::Every => "Zerados".to_owned(),
            Self::Year(year) => year.to_string(),
            Self::Undated => "Sem data".to_owned(),
        }
    }
}

/// The input is already ordered, so playthroughs of one year are neighbours. Those with no date
/// come after the others.
fn by_year(items: Vec<(Period, Tile)>) -> Vec<(Period, Vec<Tile>)> {
    let mut years: Vec<(Period, Vec<Tile>)> = Vec::new();
    for (period, tile) in items {
        match years.iter_mut().find(|(other, _)| *other == period) {
            Some((_, tiles)) => tiles.push(tile),
            None => years.push((period, vec![tile])),
        }
    }
    years.sort_by_key(|(period, _)| *period == Period::Undated);
    years
}

impl Render for FinishedView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let period = match state.route {
            Route::Finished(period) => period,
            _ => Period::Every,
        };
        if std::mem::replace(&mut self.shown, period) != period {
            self.scroll.set_offset(Point::default());
        }
        let mut found: Vec<_> = latest(state)
            .filter(|(entry, ..)| period_of(entry).is_in(period))
            .filter(|(entry, ..)| {
                self.system
                    .as_ref()
                    .is_none_or(|system| entry.data.platform.as_deref() == Some(system.as_ref()))
            })
            .collect();
        match self.sort {
            Sort::Finished => {}
            Sort::Rating => found.sort_by_key(|(entry, ..)| Reverse(entry.data.rating)),
            Sort::Title => found.sort_by_key(|(_, game, _)| format::fold(&game.data.title)),
        }
        let items: Vec<(Period, Tile)> = found
            .into_iter()
            .map(|(entry, _, tile)| (period_of(entry), tile))
            .collect();
        let count = items.len();

        let body = if items.is_empty() {
            let (title, text) = if state.library.finished.is_empty() {
                (
                    "Nenhum jogo zerado ainda",
                    "Quando terminar um jogo, registre aqui. Nada é marcado sozinho.",
                )
            } else {
                (
                    "Nada encontrado",
                    "Nenhum jogo zerado combina com esses filtros.",
                )
            };
            empty_state(IconName::Trophy, title, text).into_any_element()
        } else {
            // With one year on the page, its name is already the title.
            let is_grouped = self.sort == Sort::Finished && period == Period::Every;
            let groups: Vec<Div> = if is_grouped {
                by_year(items)
                    .into_iter()
                    .map(|(period, tiles)| {
                        v_flex()
                            .flex_none()
                            .gap_4()
                            .child(group_heading(None, period.title(), tiles.len()))
                            .child(tiles::render(tiles, window, cx))
                    })
                    .collect()
            } else {
                let tiles = items.into_iter().map(|(_, tile)| tile).collect();
                vec![tiles::render(tiles, window, cx)]
            };
            let content = v_flex().px(PAGE_PADDING).gap_8().pb_8().children(groups);
            scroll_area("finished-scroll", &self.scroll, content).into_any_element()
        };

        let title = match period {
            Period::Every => "Zerados".to_owned(),
            Period::Year(year) => format!("Zerados em {year}"),
            Period::Undated => "Zerados sem data".to_owned(),
        };
        let view = cx.entity().downgrade();
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(title, format::count(count, "registro", "registros")).px(PAGE_PADDING),
            )
            .child(
                toolbar(
                    self.systems(period, cx),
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
