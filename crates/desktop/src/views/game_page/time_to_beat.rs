//! How long the game takes, as players report it.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, TimeSource};

use crate::{
    format,
    hint::Hint as _,
    state::{AppState, Lookup},
    theme::{self, TypeScale as _, color},
    widgets::{Glassy as _, ICON_BUTTON_XS, fact_card, icon_only, placeholder, refresh_button},
};

/// Of a line of the box, the same whether it has its hours yet or not.
const ROW: Pixels = px(24.);

/// What players report, with where it comes from and a way to ask again.
pub(super) fn time_to_beat(game: &Game, lookup: Option<Lookup>) -> impl IntoElement + use<> {
    let id = game.id;
    let times = game.time_to_beat.clone();
    let pending = lookup == Some(Lookup::Pending);
    // The waiting rows are these same lines, with a block where the hours will be.
    let line = |label: &'static str, value: AnyElement| {
        h_flex()
            .h(ROW)
            .justify_between()
            .gap_3()
            .text_step(theme::CAPTION)
            .child(div().text_color(color(theme::MUTED)).child(label))
            .child(value)
    };
    let row = |label: &'static str, seconds: u32| {
        line(
            label,
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(format::hours(seconds))
                .into_any_element(),
        )
    };
    let note = |text: SharedString| {
        div()
            .text_step(theme::LABEL)
            .text_color(color(theme::MUTED))
            .child(text)
    };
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
                .gap_1()
                .children(times.main.map(|seconds| row("História", seconds)))
                .children(times.extra.map(|seconds| row("Com extras", seconds)))
                .children(times.complete.map(|seconds| row("100%", seconds)))
                .child(
                    h_flex()
                        .min_h(ROW)
                        .gap_1()
                        // Two lines for the longest, which would leave the card.
                        .child(div().flex_1().min_w_0().child(note(origin.into())))
                        .children(page.map(|url| {
                            icon_only(
                                Button::new("time-source").glassy(),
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
            .gap_1()
            .children([("História", 34.), ("Com extras", 40.), ("100%", 38.)].map(
                |(label, width)| {
                    line(
                        label,
                        placeholder().w(px(width)).h(px(14.)).into_any_element(),
                    )
                },
            ))
            .child(h_flex().h(ROW).child(placeholder().w(px(150.)).h(px(12.))))
            .into_any_element(),
        (None, Some(Lookup::Failed(error))) => v_flex()
            .id("time-error")
            .child(note("Não foi possível buscar agora.".into()))
            .hint(error)
            .into_any_element(),
        (None, Some(Lookup::Done)) => {
            note("Nem o IGDB nem o HowLongToBeat têm esse jogo.".into()).into_any_element()
        }
        (None, None) => note("Ainda não buscado.".into()).into_any_element(),
    };
    let refresh = refresh_button(Button::new("time-refresh"), pending, ICON_BUTTON_XS)
        .glassy()
        .tooltip("Buscar de novo")
        .on_click(move |_, _, cx| {
            AppState::global(cx).update(cx, |state, cx| state.look_up_time_to_beat(id, true, cx));
        });
    fact_card("Tempo para zerar", None, Some(refresh.into_any_element())).child(body)
}
