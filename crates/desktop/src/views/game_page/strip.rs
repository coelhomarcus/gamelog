//! What matters most about a game, in one line under its name: when it was last played, for how
//! long, its achievements and when it was finished.

use chrono::Local;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, PlatformGame};

use crate::{
    format,
    state::{Achievements, AppState},
    theme::{self, color},
    views::upcoming::today,
};

/// Nothing for a game with none of it, such as one that was only wished for.
pub(super) fn strip(
    id: i64,
    finished: &[FinishedEntry],
    accounts: &[PlatformGame],
    cx: &App,
) -> Option<impl IntoElement + use<>> {
    let state = AppState::get(cx);
    let elsewhere = accounts.iter().filter_map(|game| game.last_played_at).max();
    let last = state.last_played(id).max(elsewhere).map(|at| {
        let date = at.with_timezone(&Local).date_naive();
        match format::recent_day(date, today()) {
            Some(day) => day.to_owned(),
            None => format::date(date),
        }
    });
    let here: i64 = (state.sessions_of(id))
        .map(|session| session.data.minutes())
        .sum();
    // Steam also counts the sessions measured here, so adding both would count them twice.
    let on_accounts: i64 = accounts.iter().map(|game| game.playtime_minutes).sum();
    let played = here.max(on_accounts);
    let played = (played > 0).then(|| format::minutes(played));
    let achievements = match state.achievements.get(&id) {
        // Of the accounts with the game, the one where the user got further.
        Some(Achievements::Ready { report, .. }) => (report.sets.iter())
            .filter(|set| !set.achievements.is_empty())
            .map(|set| {
                let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
                (unlocked, set.achievements.len())
            })
            .max_by_key(|(unlocked, total)| unlocked * 1000 / total),
        _ => None,
    };
    let finishes = match finished {
        [] => None,
        [entry] => Some(match entry.data.finished_on {
            Some(date) => format::date(date),
            None => "Sem data".to_owned(),
        }),
        entries => Some(format!("{} vezes", entries.len())),
    };
    if last.is_none() && played.is_none() && achievements.is_none() && finishes.is_none() {
        return None;
    }
    let cells = [
        last.map(|last| cell("Última vez", last)),
        played.map(|played| cell("Tempo de jogo", played)),
        achievements.map(|(unlocked, total)| {
            let share = unlocked as f32 / total as f32;
            cell("Conquistas", format!("{unlocked} de {total}")).child(
                div()
                    .w(px(110.))
                    .h(px(4.))
                    .rounded_full()
                    .bg(color(theme::RAISED))
                    .child(
                        div()
                            .h_full()
                            .w(relative(share))
                            .rounded_full()
                            .bg(color(theme::PRIMARY)),
                    ),
            )
        }),
        finishes.map(|finishes| cell("Zerado", finishes)),
    ];
    Some(
        h_flex()
            .flex_wrap()
            .items_start()
            .gap_x_8()
            .gap_y_3()
            .px_4()
            .py_3()
            .rounded(theme::RADIUS)
            .border_1()
            .border_color(color(theme::BORDER))
            .bg(color(theme::SURFACE))
            .children(cells.into_iter().flatten()),
    )
}

fn cell(label: &'static str, value: String) -> Div {
    v_flex()
        .flex_none()
        .gap_1()
        .child(div().text_xs().text_color(color(theme::MUTED)).child(label))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(value),
        )
}
