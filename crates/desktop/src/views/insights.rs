//! The personal page. Pins and targets belong to the local profile, counts to the live catalogue.
mod charts;
mod screenshots;
mod showcase;
mod stats;
use chrono::{Datelike as _, Local};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, WindowExt as _, h_flex, input::Input, scroll::ScrollableElement as _, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Game;

use super::{game_form::text_input, profile_settings::change};
use crate::{
    format, motion, profile,
    state::{AppState, notify_error},
    theme::{self, TypeScale as _, color},
    widgets::{self, Button, Glassy as _, section_title},
};
use stats::Stats;
use std::rc::Rc;

pub fn pinned(game: &Game, cx: &App) -> bool {
    AppState::get(cx)
        .config
        .profiles
        .first()
        .is_some_and(|p| p.favorites.contains(&(game.id, game.created_at)))
}

pub fn pin_action(game: &Game, cx: &App) -> (&'static str, IconName) {
    if pinned(game, cx) {
        ("Desafixar do perfil", IconName::StarFill)
    } else {
        ("Fixar nos favoritos do perfil", IconName::Star)
    }
}

pub fn toggle(id: i64, w: &mut Window, cx: &mut App) {
    let Some(game) = AppState::get(cx).game(id) else {
        return;
    };
    let key = (id, game.created_at);
    change(w, cx, move |p| {
        if let Some(i) = p.favorites.iter().position(|k| *k == key) {
            p.favorites.remove(i);
        } else {
            p.favorites.insert(0, key);
        }
    });
}

fn goal_editor(year: i32, goal: Option<u32>, w: &mut Window, cx: &mut App) {
    let input = text_input(
        &goal.map(|n| n.to_string()).unwrap_or_default(),
        "Quantidade de zerados",
        w,
        cx,
    );
    widgets::open_dialog(w, cx, move |dialog, _, _| {
        let input = input.clone();
        dialog
            .title(format!("Meta de {year}"))
            .centered()
            .w(px(380.))
            .child(
                v_flex()
                    .gap_3()
                    .child(format!("Quantos zerados você quer registrar em {year}?"))
                    .child(Input::new(&input))
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .when(goal.is_some(), |el| {
                                el.child(
                                    Button::new("remove-goal")
                                        .glassy()
                                        .label("Remover meta")
                                        .on_click(move |_, w, cx| {
                                            change(w, cx, |p| {
                                                p.goals.remove(&year);
                                            });
                                            w.close_dialog(cx);
                                        }),
                                )
                            })
                            .child(
                                Button::new("save-goal")
                                    .accented()
                                    .label("Salvar meta")
                                    .on_click(move |_, w, cx| {
                                        let Some(n) = input
                                            .read(cx)
                                            .value()
                                            .trim()
                                            .parse::<u32>()
                                            .ok()
                                            .filter(|n| *n > 0)
                                        else {
                                            notify_error(
                                                "Informe um número inteiro maior que zero.",
                                                w,
                                                cx,
                                            );
                                            return;
                                        };
                                        change(w, cx, |p| {
                                            p.goals.insert(year, n);
                                        });
                                        w.close_dialog(cx);
                                    }),
                            ),
                    ),
            )
    });
}

fn detail(s: impl Into<SharedString>) -> Div {
    div()
        .text_step(theme::CAPTION)
        .text_color(color(theme::MUTED))
        .child(s.into())
}

const GUTTER: Pixels = px(18.);
const MARGIN: Pixels = px(32.);

fn columns(large: Div, small: Div) -> Div {
    h_flex()
        .flex_none()
        .items_start()
        .gap(GUTTER)
        .child(large)
        .child(small)
}

pub fn loading(cx: &mut App) -> Div {
    let me = profile::current(&AppState::get(cx).config);
    v_flex()
        .px(MARGIN)
        .py_6()
        .gap(GUTTER)
        .child(showcase::header(&me, &[], None, cx))
        .child(
            widgets::placeholder()
                .rounded(theme::RADIUS_XL)
                .h(px(254.))
                .w_full(),
        )
        .child(
            widgets::placeholder()
                .rounded(theme::RADIUS_XL)
                .h(super::up_next::SECTION_HEIGHT)
                .w_full(),
        )
        .child(
            widgets::placeholder()
                .rounded(theme::RADIUS_XL)
                .h(screenshots::SECTION_HEIGHT)
                .w_full(),
        )
        .child(widgets::placeholder().w(px(200.)).h(px(28.)))
        .child(
            widgets::placeholder()
                .rounded(theme::RADIUS_XL)
                .h(px(210.))
                .w_full(),
        )
}

fn year_selector(selected: Entity<i32>, year: i32, today: i32) -> Div {
    let arrow = |step: i32, icon, label: &'static str| {
        let selected = selected.clone();
        widgets::icon_only(Button::new(label).glassy(), icon, 28.)
            .tooltip(label)
            .disabled(!(1..=today + 1).contains(&(year + step)))
            .on_click(move |_, _, cx| {
                selected.update(cx, |y, cx| {
                    *y = year + step;
                    cx.notify()
                })
            })
    };
    h_flex()
        .gap_2()
        .child(arrow(-1, IconName::ChevronLeft, "Ano anterior"))
        .child(
            div()
                .id("year-value")
                .w(px(52.))
                .text_center()
                .text_step(theme::LEAD)
                .font_weight(FontWeight::SEMIBOLD)
                .child(motion::counter(year.to_string())),
        )
        .child(arrow(1, IconName::ChevronRight, "Próximo ano"))
}

pub fn render(w: &mut Window, cx: &mut App) -> AnyElement {
    let today = Local::now().year();
    let selected = w.use_keyed_state("stats-year", cx, |_, _| today);
    let year = *selected.read(cx);
    let state = AppState::get(cx);
    let me = profile::current(&state.config);
    let pins = showcase::pins(&me, cx);
    // Do not rescan the library on every frame of an animation.
    let key = SharedString::from(format!("annual-{}-{year}", state.revision));
    let stats = w.use_keyed_state(key, cx, |_, cx| {
        Rc::new(Stats::new(&AppState::get(cx).library, year))
    });
    let s = stats.read(cx).clone();
    let width = w.viewport_size().width - MARGIN * 2.;
    let side = (width * 0.33).clamp(px(304.), px(448.));
    let body = v_flex()
        .flex_none()
        .px(MARGIN)
        .py_6()
        .gap(GUTTER)
        .child(showcase::header(&me, &pins, Some(&s), cx))
        .child(columns(
            showcase::favorites(&pins, width - side - GUTTER, w, cx),
            showcase::playing(&s, side, cx),
        ))
        .child(super::up_next::section(cx))
        .child(screenshots::section(cx))
        .child(
            h_flex()
                .gap_3()
                .mt_2()
                .child(section_title("Meu ano"))
                .child(div().flex_1().h(theme::HAIRLINE).bg(color(theme::BORDER)))
                .child(year_selector(selected, year, today)),
        )
        .child(columns(
            charts::monthly(&s),
            charts::goal(&s, year, me.goals.get(&year).copied(), side),
        ))
        .child(columns(
            charts::calendar(&s, year, cx),
            charts::ratings(&s, side),
        ))
        .child(charts::breakdown(&s, side))
        .when(s.undated > 0, |el| {
            el.child(detail(format!(
                "Fora das estatísticas anuais · {} sem data de conclusão",
                format::count(s.undated, "registro", "registros")
            )))
        });
    v_flex()
        .id("profile-page")
        .size_full()
        .overflow_y_scrollbar()
        .child(body)
        .into_any_element()
}
