//! What matters most about a game, in one line beside "Jogar": when it was last played, for how
//! long, its achievements and when it was finished. And the card with what the game is.

use chrono::{DateTime, Local, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, PlatformGame};

use crate::{
    api::Subject,
    format,
    state::{Achievements, AppState},
    theme::{self, TypeScale as _, color},
    views::wishlist::today,
    widgets::{fact_card, meter},
};

/// Of a line of the label and one of the value.
pub(super) const CELL: Pixels = px(38.);
/// Of the names in the card of details.
const NAMES: Pixels = px(108.);

/// Those of a game of the catalogue. None for one with nothing to say, such as a wish.
pub(super) fn facts_of(
    game: &Game,
    finished: &[FinishedEntry],
    accounts: &[PlatformGame],
    cx: &App,
) -> Vec<Div> {
    let state = AppState::get(cx);
    let elsewhere = accounts.iter().filter_map(|game| game.last_played_at).max();
    let finishes = match finished {
        [] => None,
        [entry] => Some(match entry.data.finished_on {
            Some(date) => format::date(date),
            None => "Sem data".to_owned(),
        }),
        entries => Some(format!("{} vezes", entries.len())),
    };
    let installed = super::installed(game.id, cx);
    [
        last_played(state.last_played(game.id).max(elsewhere)),
        play_time(state.minutes_played(game.id)),
        achievements(&Subject::Game(game.id), cx),
        finishes.map(|finishes| cell(IconName::Trophy, "Zerado", value(finishes))),
        installed.and_then(|(size, is_pending)| on_disk(size, is_pending)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

pub(super) fn last_played(at: Option<DateTime<Utc>>) -> Option<Div> {
    let date = at?.with_timezone(&Local).date_naive();
    let day = match format::recent_day(date, today()) {
        Some(day) => day.to_owned(),
        None => format::date(date),
    };
    Some(cell(IconName::CalendarDays, "Última sessão", value(day)))
}

pub(super) fn play_time(minutes: i64) -> Option<Div> {
    (minutes > 0).then(|| {
        let played = value(format::minutes(minutes));
        cell(IconName::Clock, "Tempo de jogo", played)
    })
}

/// How many are unlocked, of the account where the user got further.
pub(super) fn achievements(subject: &Subject, cx: &App) -> Option<Div> {
    let Some(Achievements::Ready(report)) = AppState::get(cx).achievements.get(subject) else {
        return None;
    };
    let (unlocked, total) = (report.sets.iter())
        .filter(|set| !set.achievements.is_empty())
        .map(|set| {
            let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
            (unlocked, set.achievements.len())
        })
        .max_by_key(|(unlocked, total)| unlocked * 1000 / total)?;
    // The bar beside the count, as Steam has it, so the cell is as tall as the others.
    let count = h_flex()
        .gap_2()
        .child(value(format!("{unlocked} de {total}")))
        .child(
            div()
                .w(px(72.))
                .child(meter(unlocked as f32 / total as f32, color(theme::ACCENT))),
        );
    Some(cell(IconName::Award, "Conquistas", count))
}

/// What a game takes of the disk, or that Steam has to update it before it opens.
pub(super) fn on_disk(size: u64, is_pending: bool) -> Option<Div> {
    if is_pending {
        let pending = value("Pendente".to_owned());
        return Some(cell(IconName::Download, "Atualização", pending));
    }
    (size > 0).then(|| {
        let size = value(format::bytes(size));
        cell(IconName::HardDrive, "Espaço em disco", size)
    })
}

/// An icon of what it is, its name over its value: every cell is the same height, whatever its value.
fn cell(icon: impl Into<Icon>, label: &'static str, value: impl IntoElement) -> Div {
    h_flex()
        .flex_none()
        .h(CELL)
        .gap_2p5()
        .child(
            icon.into()
                .size(px(20.))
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
                .child(
                    h_flex()
                        .h(theme::BODY.line)
                        .whitespace_nowrap()
                        .child(value),
                ),
        )
}

fn value(text: String) -> Div {
    div()
        .text_step(theme::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(theme::STRONG))
        .child(text)
}

/// What the game is: who made it, when, and of what kind.
pub(super) fn details(rows: Vec<(&'static str, AnyElement)>) -> Option<AnyElement> {
    if rows.is_empty() {
        return None;
    }
    let rows = rows.into_iter().map(|(name, value)| {
        h_flex()
            .items_start()
            .gap_3()
            .text_step(theme::CAPTION)
            .child(
                div()
                    .flex_none()
                    .w(NAMES)
                    .text_color(color(theme::MUTED))
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_color(color(theme::STRONG))
                    .child(value),
            )
    });
    Some(
        fact_card("Detalhes", None, None)
            .child(v_flex().gap_2p5().children(rows))
            .into_any_element(),
    )
}
