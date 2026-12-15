//! Numbers about the finished games.

use std::collections::{BTreeMap, HashMap};

use chrono::{Datelike, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, scroll::ScrollableElement as _, tooltip::Tooltip, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::tiles::PAGE_PADDING,
    widgets::{block_title, choice, choices, empty_state, page_header, panel},
};

const CHART_HEIGHT: f32 = 150.;
/// The genres listed, the most played first.
const MAX_GENRES: usize = 8;
/// The months and the games listed in the time played.
const MAX_PLAYED: usize = 8;

#[derive(Default)]
pub struct StatsView {
    /// Year of the monthly chart. `None` means the latest one.
    year: Option<i32>,
}

struct Stats {
    total: usize,
    distinct_games: usize,
    average_rating: Option<f64>,
    median_days: Option<i64>,
    /// Every year from the first to the last, including empty ones.
    years: Vec<(i32, usize)>,
    months: HashMap<(i32, u32), usize>,
    systems: Vec<(String, usize)>,
    /// Playthroughs of games of each genre. A game has several, so these add up to more than the total.
    genres: Vec<(String, usize)>,
    longest: Vec<(String, i64)>,
    /// Playthroughs with each rating, from 1 to 10.
    ratings: [usize; 10],
    /// Minutes played in each month with any, the latest first.
    played_months: Vec<((i32, u32), i64)>,
    /// Minutes played of each game, the most first.
    most_played: Vec<(String, i64)>,
}

impl Stats {
    fn new(state: &AppState) -> Self {
        let games = state.games_by_id();
        let finished = &state.library.finished;
        let mut years: BTreeMap<i32, usize> = BTreeMap::new();
        let mut months: HashMap<(i32, u32), usize> = HashMap::new();
        let mut systems: HashMap<String, usize> = HashMap::new();
        let mut genres: HashMap<String, usize> = HashMap::new();
        let mut durations: Vec<(String, i64)> = Vec::new();
        for entry in finished.iter().map(|entry| &entry.data) {
            if let Some(date) = entry.finished_on {
                *years.entry(date.year()).or_default() += 1;
                *months.entry((date.year(), date.month0())).or_default() += 1;
            }
            if let Some(system) = &entry.platform {
                *systems.entry(system.clone()).or_default() += 1;
            }
            for genre in games
                .get(&entry.game_id)
                .into_iter()
                .flat_map(|game| &game.data.genres)
            {
                *genres.entry(genre.clone()).or_default() += 1;
            }
            let days = entry
                .started_on
                .zip(entry.finished_on)
                .and_then(|(start, finish)| format::days_between(start, finish));
            if let (Some(days), Some(game)) = (days, games.get(&entry.game_id)) {
                durations.push((game.data.title.clone(), days));
            }
        }

        let ratings: Vec<f64> = finished
            .iter()
            .filter_map(|entry| entry.data.rating.map(f64::from))
            .collect();
        let mut by_rating = [0; 10];
        for rating in finished.iter().filter_map(|entry| entry.data.rating) {
            if let Some(count) = by_rating.get_mut(usize::from(rating).wrapping_sub(1)) {
                *count += 1;
            }
        }
        let mut systems: Vec<_> = systems.into_iter().collect();
        systems.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut genres: Vec<_> = genres.into_iter().collect();
        genres.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        genres.truncate(MAX_GENRES);
        durations.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

        let years = match (years.keys().next(), years.keys().next_back()) {
            (Some(&first), Some(&last)) => (first..=last)
                .map(|year| (year, years.get(&year).copied().unwrap_or(0)))
                .collect(),
            _ => vec![],
        };
        let distinct: std::collections::HashSet<i64> =
            finished.iter().map(|entry| entry.data.game_id).collect();
        let mut played_months: BTreeMap<(i32, u32), i64> = BTreeMap::new();
        let mut played: HashMap<i64, i64> = HashMap::new();
        for session in state.library.sessions.iter().map(|session| &session.data) {
            let day = session.started_at.with_timezone(&Local).date_naive();
            *played_months.entry((day.year(), day.month0())).or_default() += session.minutes();
            *played.entry(session.game_id).or_default() += session.minutes();
        }
        let mut most_played: Vec<(String, i64)> = (played.into_iter())
            .filter_map(|(id, minutes)| Some((games.get(&id)?.data.title.clone(), minutes)))
            .collect();
        most_played.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        most_played.truncate(MAX_PLAYED);

        Self {
            total: finished.len(),
            distinct_games: distinct.len(),
            average_rating: (!ratings.is_empty())
                .then(|| ratings.iter().sum::<f64>() / ratings.len() as f64),
            median_days: durations.get(durations.len() / 2).map(|(_, days)| *days),
            years,
            months,
            systems,
            genres,
            longest: durations.into_iter().take(8).collect(),
            ratings: by_rating,
            played_months: (played_months.into_iter().rev()).take(MAX_PLAYED).collect(),
            most_played,
        }
    }
}

impl Render for StatsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let stats = Stats::new(AppState::get(cx));
        let page = v_flex().size_full().pt_6().gap_5().child(
            page_header("Estatísticas", "Um resumo dos seus jogos zerados").px(PAGE_PADDING),
        );
        let Some(&(latest, latest_count)) = stats.years.last() else {
            return page.child(empty_state(
                IconName::ChartColumn,
                "Sem dados ainda",
                "Os gráficos aparecem quando houver jogos zerados com data de término.",
            ));
        };
        let year = self.year.unwrap_or(latest);

        let tiles = h_flex()
            .flex_wrap()
            .gap_4()
            .child(tile(stats.total.to_string(), "jogos zerados"))
            .child(tile(stats.distinct_games.to_string(), "jogos diferentes"))
            .child(tile(latest_count.to_string(), format!("em {latest}")))
            .children(
                stats
                    .median_days
                    .map(|days| tile(format::count(days as usize, "dia", "dias"), "tempo típico")),
            )
            .children(
                stats
                    .average_rating
                    .map(|average| tile(format!("{average:.1}").replace('.', ","), "nota média")),
            );

        let by_year = stats
            .years
            .iter()
            .map(|&(year, count)| (year.to_string(), count))
            .collect();
        let by_month = format::MONTHS
            .iter()
            .enumerate()
            .map(|(month, name)| {
                let count = stats.months.get(&(year, month as u32)).copied();
                ((*name).to_owned(), count.unwrap_or(0))
            })
            .collect();
        let systems = stats
            .systems
            .iter()
            .map(|(system, count)| (system.clone(), *count as i64, count.to_string()))
            .collect();
        let genres: Vec<_> = stats
            .genres
            .iter()
            .map(|(genre, count)| (genre.clone(), *count as i64, count.to_string()))
            .collect();
        let longest = stats
            .longest
            .iter()
            .map(|(title, days)| {
                let label = format::count(*days as usize, "dia", "dias");
                (title.clone(), *days, label)
            })
            .collect();

        let ratings = stats.average_rating.map(|_| {
            let counts = stats.ratings.iter().enumerate();
            let data = counts
                .map(|(index, count)| ((index + 1).to_string(), *count))
                .collect();
            panel()
                .flex_none()
                .child(block_title("Suas notas"))
                .child(column_chart("rating", data))
        });

        page.child(
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .px(PAGE_PADDING)
                .gap_4()
                .pb_8()
                .child(tiles.flex_none())
                .child(
                    panel()
                        .flex_none()
                        .child(block_title("Zerados por ano"))
                        .child(column_chart("year", by_year)),
                )
                .child(
                    panel()
                        .flex_none()
                        .child(block_title(format!("Mês a mês em {year}")))
                        .child(choices(
                            stats
                                .years
                                .iter()
                                .rev()
                                .filter(|(_, count)| *count > 0)
                                .map(|&(option, _)| {
                                    choice(
                                        ("year-option", option as usize),
                                        option.to_string(),
                                        option == year,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, _, cx| {
                                            this.year = Some(option);
                                            cx.notify();
                                        },
                                    ))
                                }),
                        ))
                        .child(column_chart("month", by_month)),
                )
                .children(ratings)
                .child(
                    h_flex()
                        .flex_none()
                        .items_start()
                        .gap_4()
                        .child(bar_list("Por plataforma", systems).flex_1())
                        // Games typed by hand have no genre, and a catalogue of them has none to show.
                        .children(
                            (!genres.is_empty()).then(|| bar_list("Por gênero", genres).flex_1()),
                        )
                        .child(bar_list("Os que levaram mais dias", longest).flex_1()),
                )
                .children(played(&stats)),
        )
    }
}

/// What the sessions measured on this computer. Nothing before the first one.
fn played(stats: &Stats) -> Option<impl IntoElement + use<>> {
    if stats.most_played.is_empty() {
        return None;
    }
    let label = |minutes: i64| (minutes, format::minutes(minutes));
    let months = (stats.played_months.iter())
        .map(|&((year, month), minutes)| {
            let (value, text) = label(minutes);
            (
                format!("{} {year}", format::MONTHS[month as usize]),
                value,
                text,
            )
        })
        .collect();
    let games = (stats.most_played.iter())
        .map(|(title, minutes)| {
            let (value, text) = label(*minutes);
            (title.clone(), value, text)
        })
        .collect();
    Some(
        h_flex()
            .flex_none()
            .items_start()
            .gap_4()
            .child(bar_list("Tempo jogado por mês", months).flex_1())
            .child(bar_list("Mais jogados neste computador", games).flex_1()),
    )
}

fn tile(value: String, label: impl Into<SharedString>) -> impl IntoElement {
    panel()
        .flex_1()
        .min_w(px(150.))
        .gap_1()
        .child(
            div()
                .text_step(theme::DISPLAY)
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .child(value),
        )
        .child(div().text_color(color(theme::MUTED)).child(label.into()))
}

/// Vertical bars over a shared baseline. One series, so one colour and no legend.
fn column_chart(id: &'static str, data: Vec<(String, usize)>) -> impl IntoElement {
    let max = data
        .iter()
        .map(|(_, count)| *count)
        .max()
        .unwrap_or(0)
        .max(1);
    h_flex()
        .items_end()
        .gap_2()
        .children(data.into_iter().enumerate().map(|(index, (label, count))| {
            let height = CHART_HEIGHT * count as f32 / max as f32;
            let tooltip = format!("{label}: {}", format::count(count, "jogo", "jogos"));
            v_flex()
                .id((id, index))
                .group("column")
                .flex_1()
                .min_w_0()
                .items_center()
                .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                .child(
                    v_flex()
                        .h(px(CHART_HEIGHT + 24.))
                        .w_full()
                        .items_center()
                        .justify_end()
                        .gap_1()
                        .child(
                            div()
                                .text_step(theme::CAPTION)
                                .text_color(color(if count == 0 {
                                    theme::MUTED
                                } else {
                                    theme::TEXT
                                }))
                                .child(count.to_string()),
                        )
                        .child(
                            div()
                                .id("bar")
                                .w_full()
                                .max_w(px(44.))
                                .h(px(height))
                                .rounded_t(theme::RADIUS_XS)
                                .bg(color(theme::PRIMARY))
                                .group_hover("column", |this| this.bg(color(theme::ACCENT))),
                        ),
                )
                .child(div().w_full().h(theme::HAIRLINE).bg(color(theme::BORDER)))
                .child(
                    div()
                        .pt_1p5()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(label),
                )
        }))
}

/// Labelled horizontal bars, for names too long to sit under a column.
fn bar_list(title: &'static str, data: Vec<(String, i64, String)>) -> Div {
    let max = data
        .iter()
        .map(|(_, value, _)| *value)
        .max()
        .unwrap_or(0)
        .max(1);
    panel()
        .min_w_0()
        .gap_3()
        .child(block_title(title))
        .children(data.into_iter().map(|(label, value, value_label)| {
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_4()
                        .text_step(theme::CAPTION)
                        .child(div().min_w_0().truncate().child(label))
                        .child(
                            div()
                                .flex_none()
                                .text_color(color(theme::MUTED))
                                .child(value_label),
                        ),
                )
                .child(
                    div()
                        .w(relative(value as f32 / max as f32))
                        .h(px(6.))
                        .rounded_r(theme::RADIUS_XS)
                        .bg(color(theme::PRIMARY)),
                )
        }))
}
