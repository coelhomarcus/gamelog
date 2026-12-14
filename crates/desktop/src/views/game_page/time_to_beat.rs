//! How long the game takes, as players report it.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, TimeSource};

use crate::{
    format,
    state::{AppState, Lookup},
    theme::{self, color},
    widgets::{ICON_BUTTON_XS, icon_only, placeholder, refresh_button},
};

/// What players report, with where it comes from and a way to ask again.
pub(super) fn time_to_beat(game: &Game, lookup: Option<Lookup>) -> impl IntoElement + use<> {
    let id = game.id;
    let times = game.time_to_beat.clone();
    let pending = lookup == Some(Lookup::Pending);
    let row = |label: &'static str, seconds: u32| {
        h_flex()
            .justify_between()
            .gap_3()
            .child(div().text_color(color(theme::MUTED)).child(label))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(color(theme::STRONG))
                    .child(format::hours(seconds)),
            )
    };
    let note = |text: SharedString| div().text_xs().text_color(color(theme::MUTED)).child(text);
    let body = match (&times, lookup) {
        (Some(times), _) => {
            let source = match times.source {
                TimeSource::Igdb => "IGDB",
                TimeSource::Howlongtobeat => "HowLongToBeat",
            };
            let origin = match times.submissions {
                Some(count) => format!(
                    "Média de {} no {source}",
                    format::count(count as usize, "jogador", "jogadores")
                ),
                None => format!("Segundo o {source}"),
            };
            let page = (times.source == TimeSource::Howlongtobeat)
                .then(|| format!("https://howlongtobeat.com/game/{}", times.external_id));
            v_flex()
                .gap_1p5()
                .children(times.main.map(|seconds| row("História", seconds)))
                .children(times.extra.map(|seconds| row("Com extras", seconds)))
                .children(times.complete.map(|seconds| row("100%", seconds)))
                .child(
                    h_flex()
                        .gap_1()
                        .child(note(origin.into()))
                        .children(page.map(|url| {
                            icon_only(
                                Button::new("time-source").ghost().xsmall(),
                                IconName::ExternalLink,
                                ICON_BUTTON_XS,
                            )
                            .tooltip("Abrir no HowLongToBeat")
                            .on_click(move |_, _, cx| cx.open_url(&url))
                        })),
                )
                .into_any_element()
        }
        (None, Some(Lookup::Pending)) => v_flex()
            .gap_1p5()
            .children([("História", 52.), ("Com extras", 44.), ("100%", 60.)].map(
                |(label, width)| {
                    h_flex()
                        .justify_between()
                        .child(div().text_color(color(theme::MUTED)).child(label))
                        .child(placeholder().w(px(width)))
                },
            ))
            .into_any_element(),
        (None, Some(Lookup::Failed(error))) => v_flex()
            .id("time-error")
            .child(note("Não foi possível buscar agora.".into()))
            .tooltip(move |window, cx| Tooltip::new(error.clone()).build(window, cx))
            .into_any_element(),
        (None, Some(Lookup::Done)) => {
            note("Nem o IGDB nem o HowLongToBeat têm esse jogo.".into()).into_any_element()
        }
        (None, None) => note("Ainda não buscado.".into()).into_any_element(),
    };
    v_flex()
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(
                    div()
                        .text_sm()
                        .text_color(color(theme::MUTED))
                        .child("Tempo para zerar"),
                )
                .child(
                    refresh_button(
                        Button::new("time-refresh").xsmall(),
                        pending,
                        ICON_BUTTON_XS,
                    )
                    .tooltip("Buscar de novo")
                    .on_click(move |_, _, cx| {
                        AppState::global(cx)
                            .update(cx, |state, cx| state.look_up_time_to_beat(id, true, cx));
                    }),
                ),
        )
        .child(body)
}
