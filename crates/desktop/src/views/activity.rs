//! "Atividade": what happened, day by day: what was played here, started, finished and added.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::{DateTime, Local, NaiveDate, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Library};

use crate::{
    format,
    nav::Route,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{tiles::PAGE_PADDING, upcoming::today},
    widgets::{cover, empty_state, page_header, panel, scroll_area, stars, system_tag},
};

/// Days with something to tell, shown at first and more at each request.
const DAYS: usize = 30;
/// A day with more games added than this was an import, and only their number matters.
const MAX_ADDED: usize = 4;
/// Beyond this a line is too long to follow.
const MAX_WIDTH: Pixels = px(860.);
const COVER: Pixels = px(36.);

/// Something that happened in a day. In the order a day tells it.
#[derive(Debug, Clone, PartialEq)]
enum Event {
    Finished(FinishedEntry),
    Played {
        game: i64,
        minutes: i64,
        sessions: usize,
        first: DateTime<Utc>,
        last: DateTime<Utc>,
    },
    Started(i64),
    Added(i64),
    /// Too many games to name.
    Imported(usize),
}

/// What the library knows of each day, the latest first.
fn days(
    library: &Library,
    day_of: impl Fn(DateTime<Utc>) -> NaiveDate,
) -> Vec<(NaiveDate, Vec<Event>)> {
    let mut finished: BTreeMap<NaiveDate, Vec<Event>> = BTreeMap::new();
    let mut started: BTreeMap<NaiveDate, HashSet<i64>> = BTreeMap::new();
    for entry in &library.finished {
        if let Some(date) = entry.data.finished_on {
            let event = Event::Finished(entry.clone());
            finished.entry(date).or_default().push(event);
        }
        if let Some(date) = entry.data.started_on {
            started.entry(date).or_default().insert(entry.data.game_id);
        }
    }

    let mut added: BTreeMap<NaiveDate, Vec<i64>> = BTreeMap::new();
    for game in &library.games {
        added
            .entry(day_of(game.created_at))
            .or_default()
            .push(game.id);
        if let Some(date) = game.data.started_on {
            started.entry(date).or_default().insert(game.id);
        }
    }

    let mut played: BTreeMap<NaiveDate, HashMap<i64, Event>> = BTreeMap::new();
    for session in &library.sessions {
        let data = &session.data;
        let events = played.entry(day_of(data.started_at)).or_default();
        let event = events.entry(data.game_id).or_insert(Event::Played {
            game: data.game_id,
            minutes: 0,
            sessions: 0,
            first: data.started_at,
            last: data.ended_at,
        });
        if let Event::Played {
            minutes,
            sessions,
            first,
            last,
            ..
        } = event
        {
            *minutes += data.minutes();
            *sessions += 1;
            *first = data.started_at.min(*first);
            *last = data.ended_at.max(*last);
        }
    }

    let dates: HashSet<NaiveDate> = (finished.keys())
        .chain(started.keys())
        .chain(added.keys())
        .chain(played.keys())
        .copied()
        .collect();
    let mut days: Vec<(NaiveDate, Vec<Event>)> = dates
        .into_iter()
        .map(|date| {
            let mut events = finished.remove(&date).unwrap_or_default();
            let mut sessions: Vec<Event> = (played.remove(&date).unwrap_or_default())
                .into_values()
                .collect();
            sessions.sort_by_key(|event| match event {
                Event::Played { last, .. } => std::cmp::Reverse(*last),
                _ => std::cmp::Reverse(DateTime::UNIX_EPOCH),
            });
            events.extend(sessions);
            let mut starts: Vec<i64> = (started.remove(&date).unwrap_or_default())
                .into_iter()
                .collect();
            starts.sort_unstable();
            events.extend(starts.into_iter().map(Event::Started));
            let games = added.remove(&date).unwrap_or_default();
            if games.len() > MAX_ADDED {
                events.push(Event::Imported(games.len()));
            } else {
                events.extend(games.into_iter().map(Event::Added));
            }
            (date, events)
        })
        .collect();
    days.sort_by_key(|(date, _)| std::cmp::Reverse(*date));
    days
}

pub struct ActivityView {
    shown: usize,
    /// What is on screen, worked out again when the library or the clock's day change: the window
    /// redraws for every image that arrives.
    days: Vec<(NaiveDate, Vec<Event>)>,
    key: Option<u64>,
    scroll: ScrollHandle,
}

impl ActivityView {
    pub fn new() -> Self {
        Self {
            shown: DAYS,
            days: Vec::new(),
            key: None,
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for ActivityView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        if self.key != Some(state.revision) {
            self.key = Some(state.revision);
            self.days = days(&state.library, |at| at.with_timezone(&Local).date_naive());
        }
        let rest = self.days.len().saturating_sub(self.shown);
        let today = today();
        let shown: Vec<_> = self.days.iter().take(self.shown).cloned().collect();
        let body = if shown.is_empty() {
            empty_state(
                IconName::NotebookText,
                "Nada registrado ainda",
                "O que você jogar neste computador, zerar ou adicionar aparece aqui, dia a dia.",
            )
            .into_any_element()
        } else {
            let days: Vec<_> = shown
                .into_iter()
                .map(|(date, events)| {
                    let lines: Vec<_> = events
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, event)| line((date, index), event, cx))
                        .collect();
                    v_flex()
                        .flex_none()
                        .gap_2()
                        .child(day_heading(date, today))
                        .children(lines)
                })
                .collect();
            let content = v_flex()
                .max_w(MAX_WIDTH + PAGE_PADDING * 2.)
                .px(PAGE_PADDING)
                .pb_8()
                .gap_6()
                .children(days)
                .when(rest > 0, |this| {
                    this.child(
                        h_flex().justify_center().child(
                            Button::new("more-days")
                                .ghost()
                                .label("Mostrar dias anteriores")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.shown += DAYS;
                                    cx.notify();
                                })),
                        ),
                    )
                });
            scroll_area("activity-scroll", &self.scroll, content).into_any_element()
        };
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(
                    "Atividade",
                    "O que você jogou, zerou e adicionou, dia a dia",
                )
                .px(PAGE_PADDING),
            )
            .child(body)
    }
}

fn day_heading(date: NaiveDate, today: NaiveDate) -> impl IntoElement {
    let name = match format::recent_day(date, today) {
        Some(day) => day.to_owned(),
        None => format::long_date(date),
    };
    h_flex()
        .gap_3()
        .child(
            div()
                .text_step(theme::SECTION)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(name),
        )
        .child(div().flex_1().h(theme::HAIRLINE).bg(color(theme::BORDER)))
}

/// Nothing for a game that left the catalogue.
fn line(key: (NaiveDate, usize), event: Event, cx: &mut App) -> Option<AnyElement> {
    let (id, icon, tint, verb) = match &event {
        Event::Finished(entry) => (entry.data.game_id, IconName::Trophy, theme::ACCENT, "Zerou"),
        Event::Played { game, .. } => (*game, IconName::Gamepad2, theme::SUCCESS, "Jogou"),
        Event::Started(game) => (*game, IconName::Flag, theme::MUTED, "Começou"),
        Event::Added(game) => (*game, IconName::Plus, theme::MUTED, "Adicionou"),
        Event::Imported(count) => {
            return Some(
                h_flex()
                    .px_3()
                    .py_1p5()
                    .gap_3()
                    .text_color(color(theme::MUTED))
                    .child(Icon::new(IconName::Plus).size_4())
                    .child(format!("Adicionou {count} jogos ao catálogo"))
                    .into_any_element(),
            );
        }
    };
    let game = AppState::get(cx).game(id)?.data.clone();
    let details = match &event {
        Event::Played {
            minutes,
            sessions,
            first,
            last,
            ..
        } => {
            let time = |at: &DateTime<Utc>| at.with_timezone(&Local).format("%H:%M").to_string();
            let span = format!("{} às {}", time(first), time(last));
            let mut parts = vec![format::minutes(*minutes)];
            if *sessions > 1 {
                parts.push(format!("{sessions} sessões"));
            }
            parts.push(span);
            Some(parts.join(" · "))
        }
        Event::Finished(entry) => {
            format::duration(&entry.data).map(|days| format!("em {}", format::days(days)))
        }
        _ => None,
    };
    let title = h_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(Icon::new(icon).size_4().flex_none().text_color(color(tint)))
        .child(
            div()
                .flex_none()
                .text_color(color(theme::MUTED))
                .child(verb),
        )
        .child(
            div()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(game.title.clone()),
        );
    let details = details.map(|details| {
        div()
            .flex_none()
            .text_sm()
            .text_color(color(theme::MUTED))
            .child(details)
    });
    let key = SharedString::from(format!("event-{}-{}", key.0, key.1));
    let open = move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
        AppState::navigate(Route::Game(id), cx);
    };
    // Finishing a game is what the diary is for, so it gets room for the opinion.
    if let Event::Finished(entry) = event {
        let data = entry.data;
        let image = cover(&game, px(56.), cx);
        return Some(
            panel()
                .id(key)
                .p_3()
                .cursor_pointer()
                .hover(|this| this.border_color(color(theme::PRIMARY)))
                .on_click(open)
                .child(
                    h_flex().items_start().gap_4().child(image).child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(h_flex().gap_3().child(title).children(details))
                            .child(
                                h_flex()
                                    .gap_3()
                                    .children(data.rating.map(|rating| stars(rating, px(16.))))
                                    .children(data.platform.map(system_tag)),
                            )
                            .when(!data.notes.is_empty(), |this| {
                                this.child(div().text_sm().line_clamp(3).child(data.notes))
                            }),
                    ),
                )
                .into_any_element(),
        );
    }
    let image = cover(&game, COVER, cx);
    Some(
        h_flex()
            .id(key)
            .px_3()
            .py_1p5()
            .gap_4()
            .rounded(theme::RADIUS)
            .cursor_pointer()
            .hover(|this| this.bg(color(theme::SURFACE)))
            .on_click(open)
            .child(image)
            .child(title)
            .children(details)
            .into_any_element(),
    )
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate, Utc};
    use uroboros_shared::{
        FinishedEntry, FinishedInput, Game, GameInput, Library, PlaySession, PlaySessionInput,
    };

    use super::{Event, days};

    fn at(text: &str) -> DateTime<Utc> {
        text.parse().unwrap()
    }

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn game(id: i64, added: &str) -> Game {
        Game {
            id,
            data: GameInput::default(),
            time_to_beat: None,
            created_at: at(added),
            updated_at: at(added),
        }
    }

    fn session(id: i64, game_id: i64, started_at: &str, ended_at: &str) -> PlaySession {
        PlaySession {
            id,
            data: PlaySessionInput {
                game_id,
                started_at: at(started_at),
                ended_at: at(ended_at),
            },
        }
    }

    #[test]
    fn tells_each_day_with_the_sessions_of_a_game_together() {
        let entry = FinishedEntry {
            id: 1,
            data: FinishedInput {
                game_id: 2,
                started_on: Some(day("2026-12-01")),
                finished_on: Some(day("2026-12-03")),
                ..FinishedInput::default()
            },
        };
        let mut games = vec![game(1, "2026-12-01T10:00:00Z")];
        games.extend((2..8).map(|id| game(id, "2026-11-20T10:00:00Z")));
        let library = Library {
            games,
            finished: vec![entry.clone()],
            platform_games: vec![],
            sessions: vec![
                session(2, 1, "2026-12-03T20:00:00Z", "2026-12-03T21:00:00Z"),
                session(1, 1, "2026-12-03T14:00:00Z", "2026-12-03T14:30:00Z"),
            ],
        };
        assert_eq!(
            days(&library, |at| at.date_naive()),
            [
                (
                    day("2026-12-03"),
                    vec![
                        Event::Finished(entry),
                        Event::Played {
                            game: 1,
                            minutes: 90,
                            sessions: 2,
                            first: at("2026-12-03T14:00:00Z"),
                            last: at("2026-12-03T21:00:00Z"),
                        },
                    ]
                ),
                (day("2026-12-01"), vec![Event::Started(2), Event::Added(1)]),
                (day("2026-11-20"), vec![Event::Imported(6)]),
            ]
        );
    }
}
