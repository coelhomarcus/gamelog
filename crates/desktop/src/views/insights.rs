//! The personal page. Targets belong to the local profile, counts to the live catalogue.
//!
//! It is laid on three columns at every width the window allows, and each card takes one, two or
//! all of them, so that cards of a row line up and none stretches across the page alone.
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

use super::{game_form::text_input, profile_settings::change};
use crate::{
    format, motion, profile,
    state::{AppState, notify_error},
    theme::{self, TypeScale as _, color},
    widgets::{self, Button, Glassy as _, panel, section_title},
};
use stats::Stats;
use std::rc::Rc;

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

const GUTTER: Pixels = px(16.);
const MARGIN: Pixels = px(32.);
/// Wider than this the columns stop growing and the page is centred: a card of a third of a wide
/// screen would only spread its few lines out.
const MAX_WIDTH: Pixels = px(1600.);
/// Of every card of the year, so that the rows line up whatever each one holds.
const CARD: Pixels = px(204.);
/// Of the games in play and of the queue beside them.
const NOW: Pixels = px(220.);

#[derive(Clone, Copy)]
struct Grid {
    column: Pixels,
}

impl Grid {
    fn new(w: &Window) -> Self {
        let width = (w.viewport_size().width - MARGIN * 2.).min(MAX_WIDTH);
        Self {
            column: (width - GUTTER * 2.) / 3.,
        }
    }

    /// The width of a card over `n` columns, the gutters between them included.
    fn span(self, n: u8) -> Pixels {
        self.column * f32::from(n) + GUTTER * f32::from(n.saturating_sub(1))
    }
}

fn row(cards: impl IntoIterator<Item = impl IntoElement>) -> Div {
    h_flex()
        .flex_none()
        .items_start()
        .gap(GUTTER)
        .children(cards)
}

/// A card of the profile: tighter than a panel elsewhere, since three sit side by side.
fn card(width: Pixels, height: Pixels) -> Div {
    panel().flex_none().w(width).h(height).p_4().gap_3()
}

/// What sets a part of the page apart from the one above it: its title over a rule.
fn divider(title: &'static str) -> Div {
    h_flex()
        .gap_3()
        .mt_3()
        .child(section_title(title))
        .child(div().flex_1().h(theme::HAIRLINE).bg(color(theme::BORDER)))
}

/// The page laid out, centred in the window, around what it holds.
fn page(grid: Grid) -> Div {
    v_flex().w(grid.span(3)).flex_none().py_6().gap(GUTTER)
}

fn centred(page: Div) -> Div {
    v_flex().w_full().items_center().px(MARGIN).child(page)
}

pub fn loading(w: &mut Window, cx: &mut App) -> Div {
    let me = profile::current(&AppState::get(cx).config);
    let grid = Grid::new(w);
    let block = |width: Pixels, height: Pixels| {
        widgets::placeholder()
            .flex_none()
            .rounded(theme::RADIUS_XL)
            .w(width)
            .h(height)
    };
    let cards = |spans: &[u8]| row(spans.iter().map(|&n| block(grid.span(n), CARD)));
    centred(
        page(grid)
            .child(showcase::header(&me, None, cx))
            .child(row([block(grid.span(1), NOW), block(grid.span(2), NOW)]))
            .child(block(grid.span(3), screenshots::SECTION_HEIGHT))
            .child(divider("Meu ano"))
            .child(cards(&[1, 1, 1]))
            .child(cards(&[2, 1]))
            .child(cards(&[2, 1])),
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
    // Do not rescan the library on every frame of an animation.
    let key = SharedString::from(format!("annual-{}-{year}", state.revision));
    let stats = w.use_keyed_state(key, cx, |_, cx| {
        Rc::new(Stats::new(&AppState::get(cx).library, year))
    });
    let s = stats.read(cx).clone();
    let grid = Grid::new(w);
    let one = grid.span(1);
    let two = grid.span(2);
    let body = page(grid)
        .child(showcase::header(&me, Some(&s), cx))
        .child(row([
            showcase::playing(&s, one, cx),
            super::up_next::section(cx).w(two).h(NOW),
        ]))
        .child(screenshots::section(cx))
        .child(divider("Meu ano").child(year_selector(selected, year, today)))
        .child(row([
            charts::goal(&s, year, me.goals.get(&year).copied(), one),
            charts::ratings(&s, one),
            charts::backlog(&s, one),
        ]))
        .child(row([
            charts::monthly(&s, two),
            charts::ranking(
                IconName::Layers,
                "Zerados por sistema",
                &s.platforms,
                true,
                one,
            ),
        ]))
        .child(row([
            charts::calendar(&s, year, two, cx),
            charts::ranking(
                IconName::Wrench,
                "Desenvolvedoras",
                &s.developers,
                false,
                one,
            ),
        ]))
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
        .child(centred(body))
        .into_any_element()
}
