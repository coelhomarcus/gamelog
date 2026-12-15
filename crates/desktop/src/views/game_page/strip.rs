//! What matters most about a game, in one line under its name: when it was last played, for how
//! long, its achievements and when it was finished.

use chrono::Local;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, PlatformGame};

use crate::{
    format,
    state::{Achievements, AppState},
    theme::{self, TypeScale as _, color},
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
    let played = state.minutes_played(id);
    let played = (played > 0).then(|| format::minutes(played));
    let achievements = match state.achievements.get(&id) {
        // Of the accounts with the game, the one where the user got further.
        Some(Achievements::Ready(report)) => (report.sets.iter())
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
        last.map(|last| cell(IconName::CalendarDays, "Última vez", value(last))),
        played.map(|played| cell(IconName::Clock, "Tempo de jogo", value(played))),
        achievements.map(|(unlocked, total)| {
            let share = unlocked as f32 / total as f32;
            // The bar beside the count, as Steam has it, so the cell is as tall as the others.
            let count = h_flex()
                .gap_2()
                .child(value(format!("{unlocked} de {total}")))
                .child(
                    div()
                        .w(px(72.))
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
                );
            cell(IconName::Award, "Conquistas", count)
        }),
        finishes.map(|finishes| cell(IconName::Trophy, "Zerado", value(finishes))),
    ];
    Some(
        h_flex()
            .flex_wrap()
            .items_center()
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

/// An icon of what it is, its name over its value: every cell is the same height, whatever its value.
fn cell(icon: IconName, label: &'static str, value: impl IntoElement) -> Div {
    h_flex()
        .flex_none()
        .h(CELL)
        .gap_2p5()
        .child(
            Icon::new(icon)
                .size(px(22.))
                .flex_none()
                .text_color(color(theme::MUTED)),
        )
        .child(
            v_flex()
                .child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(label),
                )
                .child(h_flex().h(theme::BODY.line).child(value)),
        )
}

fn value(text: String) -> Div {
    div()
        .text_step(theme::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(text)
}

/// A line of the label and one of the value.
const CELL: Pixels = px(38.);
