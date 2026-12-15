//! The time the game ran on this computer, session by session.

use chrono::{DateTime, Local, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::PlaySession;

use crate::{
    edit::Edit,
    format,
    state::{AppState, change},
    theme::{self, TypeScale as _, color},
    widgets::{confirm_removal, section_heading},
};

/// The latest ones; the total counts them all.
const SHOWN: usize = 5;

/// Nothing for a game never measured here.
pub(super) fn sessions(game_id: i64, cx: &App) -> Option<impl IntoElement + use<>> {
    let state = AppState::get(cx);
    let sessions: Vec<PlaySession> = state.sessions_of(game_id).cloned().collect();
    let running = state.playing_since(game_id);
    if sessions.is_empty() && running.is_none() {
        return None;
    }
    let minutes: i64 = sessions.iter().map(|session| session.data.minutes()).sum();
    let summary = match sessions.len() {
        0 => None,
        count => Some(format!(
            "{} em {}",
            format::minutes(minutes),
            format::count(count, "sessão", "sessões")
        )),
    };
    let now = running.map(|since| {
        let minutes = (Utc::now() - since).num_minutes();
        h_flex()
            .gap_2()
            .text_step(theme::CAPTION)
            .text_color(color(theme::SUCCESS))
            .child(div().size_2().rounded_full().bg(color(theme::SUCCESS)))
            .child(format!(
                "Aberto agora, desde {} ({})",
                time(since),
                format::minutes(minutes)
            ))
    });
    Some(
        v_flex()
            .gap_3()
            .child(section_heading("Sessões", summary))
            .children(now)
            .children(sessions.into_iter().take(SHOWN).map(session))
            .child(div().text_step(theme::LABEL).text_color(color(theme::MUTED)).child(
                "Medido enquanto o jogo roda neste computador, aberto pelo Uroboros ou não.",
            )),
    )
}

fn session(session: PlaySession) -> impl IntoElement {
    let id = session.id;
    let data = session.data;
    let day = format::date(data.started_at.with_timezone(&Local).date_naive());
    let when = format!(
        "{day}, {} às {}",
        time(data.started_at),
        time(data.ended_at)
    );
    h_flex()
        .id(("session", id as u64))
        .group("session")
        .gap_3()
        .text_step(theme::CAPTION)
        .child(div().flex_1().min_w_0().truncate().child(when))
        .child(
            div()
                .flex_none()
                .text_color(color(theme::MUTED))
                .child(format::minutes(data.minutes())),
        )
        .child(
            div()
                .invisible()
                .group_hover("session", |this| this.visible())
                .child(
                    Button::new(("remove-session", id as u64))
                        .secondary()
                        .compact()
                        .icon(IconName::Trash)
                        .tooltip("Remover sessão")
                        .on_click(move |_, window, cx| remove(id, window, cx)),
                ),
        )
}

fn remove(id: i64, window: &mut Window, cx: &mut App) {
    confirm_removal(
        "Remover sessão?",
        "O tempo dela sai do total do jogo e das estatísticas.",
        window,
        cx,
        move |window, cx| {
            change(window, cx, "Sessão removida", move |api| async move {
                api.delete_session(id).await?;
                Ok(Edit::SessionRemoved(id))
            });
        },
    );
}

fn time(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local).format("%H:%M").to_string()
}
