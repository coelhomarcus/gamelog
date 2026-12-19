//! Annual summaries, with current backlog coverage kept separate from dated playthroughs.
use super::{CARD, Stats, card, detail, goal_editor};
use crate::{
    format,
    hint::Hint as _,
    motion, systems,
    theme::{self, TypeScale as _, color},
    widgets::{self, Button, Glassy as _, section_title},
};
use chrono::{Datelike as _, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, progress::ProgressCircle, v_flex};
use gpui_kit::{prelude::*, *};

const MONTHS: [&str; 12] = [
    "Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov", "Dez",
];
/// Of the bars of the months, and of the notes, which share their card with a line of numbers.
const PLOT: Pixels = px(112.);
const NOTES_PLOT: Pixels = px(84.);

fn heading(icon: IconName, title: &'static str, tint: Hsla) -> Div {
    h_flex()
        .gap_2()
        .child(Icon::new(icon).size(px(17.)).text_color(tint))
        .child(section_title(title))
}

pub(super) fn goal(s: &Stats, year: i32, goal: Option<u32>, width: Pixels) -> Div {
    let n = s.finished.iter().sum::<usize>();
    let goal = goal.filter(|&n| n > 0);
    let done = goal.is_some_and(|g| n >= g as usize);
    let tint = color(if done { theme::GOLD } else { theme::SUCCESS });
    let percent = goal.map_or(0, |g| (n * 100 / g as usize).min(100));
    let message = match goal {
        Some(_) if done => "Meta alcançada".to_owned(),
        Some(g) => format!("{} para atingir a meta", g as usize - n),
        None => "Defina sua meta de zerados.".into(),
    };
    let ring = ProgressCircle::new("year-goal")
        .size(px(92.))
        .color(tint)
        .value(percent as f32)
        .accessibility_label(format!("Meta de {year}"))
        .child(
            div()
                .id("progress-text")
                .text_step(theme::SUBHEADING)
                .font_weight(FontWeight::BOLD)
                .when_some(goal, |el, _| {
                    el.child(motion::counter(format!("{percent}%")))
                })
                .when(goal.is_none(), |el| {
                    el.child(Icon::new(IconName::Trophy).size(px(29.)).text_color(tint))
                }),
        );
    card(width, CARD)
        .gap_2()
        .child(
            h_flex()
                .justify_between()
                .child(heading(IconName::Trophy, "Meta anual", tint))
                .child(
                    Button::new("target")
                        .glassy()
                        .icon(if goal.is_some() {
                            IconName::Pencil
                        } else {
                            IconName::Plus
                        })
                        .label(if goal.is_some() {
                            "Editar"
                        } else {
                            "Definir meta"
                        })
                        .on_click(move |_, w, cx| goal_editor(year, goal, w, cx)),
                ),
        )
        .child(
            h_flex()
                .flex_1()
                .gap_5()
                .child(div().flex_none().size(px(92.)).child(ring))
                .child(
                    v_flex()
                        .flex_1()
                        .gap_1()
                        .child(
                            div()
                                .id("finished-number")
                                .text_step(theme::HEADING)
                                .font_weight(FontWeight::BOLD)
                                .text_color(color(theme::STRONG))
                                .child(motion::counter(
                                    goal.map_or_else(|| n.to_string(), |g| format!("{n} / {g}")),
                                )),
                        )
                        .child(detail(message).when(done, |el| el.text_color(tint))),
                ),
        )
        .child(detail(format!(
            "{} · {}",
            format::count(s.titles, "jogo diferente", "jogos diferentes"),
            format::count(n.saturating_sub(s.titles), "rejogada", "rejogadas")
        )))
}

fn bar(id: &'static str, n: usize, peak: usize, tint: Hsla, plot: Pixels) -> impl IntoElement {
    div()
        .id(id)
        .w(px(10.))
        .flex_none()
        .child(motion::draw(move |w, cx| {
            let ratio = motion::value(
                "height",
                n as f32 / peak.max(1) as f32,
                motion::EMPHASIS,
                w,
                cx,
            );
            div()
                .w_full()
                .h(if ratio > 0. {
                    (plot * ratio).max(px(3.))
                } else {
                    px(0.)
                })
                .rounded_t(theme::RADIUS_XS)
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(tint, 0.),
                    linear_color_stop(tint.opacity(0.55), 1.),
                ))
        }))
}

fn legend(n: usize, singular: &str, plural: &str, tint: Hsla) -> Div {
    h_flex()
        .gap_1p5()
        .child(div().size(px(8.)).rounded_full().bg(tint))
        .child(detail(format::count(n, singular, plural)).text_color(color(theme::TEXT)))
}

pub(super) fn monthly(s: &Stats, width: Pixels) -> Div {
    let high = s
        .finished
        .iter()
        .chain(&s.added)
        .copied()
        .max()
        .unwrap_or_default();
    let step = high.div_ceil(4).max(1);
    let added = theme::status_color(uroboros_shared::GameStatus::Backlog);
    let finished = color(theme::SUCCESS);
    let grid = v_flex()
        .absolute()
        .inset_0()
        .justify_between()
        .children((0..=4).rev().map(|i| {
            h_flex()
                .relative()
                .h(px(1.))
                .child(
                    detail((i * step).to_string())
                        .absolute()
                        .left_0()
                        .top(-theme::CAPTION.line * 0.5),
                )
                .child(div().ml(px(34.)).flex_1().h(px(1.)).bg(widgets::sheen()))
        }));
    let plot = h_flex()
        .relative()
        .h(PLOT)
        .child(grid)
        .pl(px(34.))
        .children(MONTHS.into_iter().enumerate().map(|(i, m)| {
            let a = s.added[i];
            let f = s.finished[i];
            h_flex()
                .id(("month", i))
                .flex_1()
                .h_full()
                .relative()
                .items_end()
                .justify_center()
                .gap(px(3.))
                .rounded(theme::RADIUS_XS)
                .hover(|el| el.bg(widgets::sheen()))
                .child(bar("added", a, step * 4, added, PLOT))
                .child(bar("finished", f, step * 4, finished, PLOT))
                .child(
                    detail(m)
                        .absolute()
                        .top(PLOT + px(6.))
                        .left_0()
                        .w_full()
                        .text_center(),
                )
                .hint(format!(
                    "{m} · {} · {}",
                    format::count(a, "adicionado", "adicionados"),
                    format::count(f, "zerado", "zerados")
                ))
        }));
    card(width, CARD)
        .gap_0()
        .justify_between()
        .child(
            h_flex()
                .justify_between()
                .child(heading(IconName::CalendarDays, "Atividade mensal", added))
                .child(
                    h_flex()
                        .gap_4()
                        .child(legend(
                            s.added.iter().sum(),
                            "adicionado",
                            "adicionados",
                            added,
                        ))
                        .child(legend(
                            s.finished.iter().sum(),
                            "zerado",
                            "zerados",
                            finished,
                        )),
                ),
        )
        .child(plot.mb(px(27.)))
}

pub(super) fn ratings(s: &Stats, width: Pixels) -> Div {
    let n = s.ratings.iter().sum();
    let gold = color(theme::GOLD);
    let peak = s.ratings.iter().max().copied().unwrap_or_default();
    let bars =
        h_flex()
            .items_end()
            .flex_1()
            .gap_1()
            .children(s.ratings.iter().copied().enumerate().map(|(i, count)| {
                v_flex()
                    .id(("rating-column", i))
                    .flex_1()
                    .gap_1()
                    .items_center()
                    .rounded(theme::RADIUS_XS)
                    .hover(|el| el.bg(widgets::sheen()))
                    .child(
                        div()
                            .text_step(theme::LABEL)
                            .text_color(gold)
                            .child(if count > 0 {
                                count.to_string()
                            } else {
                                String::new()
                            }),
                    )
                    .child(bar("count", count, peak, gold, NOTES_PLOT))
                    .child(detail((i + 1).to_string()))
                    .hint(format!(
                        "Nota {} · {}",
                        i + 1,
                        format::count(count, "avaliação", "avaliações")
                    ))
            }));
    card(width, CARD)
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .child(heading(IconName::StarFill, "Notas", gold))
                .child(
                    detail(if n > 0 {
                        format!(
                            "Média {} · {}",
                            s.average(),
                            format::count(n, "nota", "notas")
                        )
                    } else {
                        format::count(n, "nota", "notas")
                    })
                    .truncate(),
                ),
        )
        .when(n > 0, |el| el.child(bars))
        .when(n == 0, |el| {
            el.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(widgets::stars(0, px(21.)))
                    .child(detail("Sem avaliações neste ano.")),
            )
        })
}

pub(super) fn calendar(s: &Stats, year: i32, width: Pixels, cx: &App) -> Div {
    let mut weeks = Vec::new();
    let green = color(theme::SUCCESS);
    let tint = |n: usize| {
        if n == 0 {
            widgets::sheen()
        } else {
            green.opacity((0.25 + 0.25 * n as f32).min(1.))
        }
    };
    for day in (1..=366).filter_map(|n| NaiveDate::from_yo_opt(year, n)) {
        let row = day.weekday().num_days_from_monday();
        if weeks.is_empty() || row == 0 {
            weeks.push(v_flex().flex_1().gap(px(3.)).pt(px(row as f32 * 13.)));
        }
        let games = s.days.get(&day).map(Vec::as_slice).unwrap_or_default();
        let n = games.len();
        let names = games
            .iter()
            .take(4)
            .filter_map(|&id| {
                crate::state::AppState::get(cx)
                    .game(id)
                    .map(|g| g.data.title.clone())
            })
            .collect::<Vec<_>>();
        if let Some(week) = weeks.last_mut() {
            week.extend([div()
                .id(("day", day.ordinal() as usize))
                .h(px(10.))
                .w_full()
                .rounded(px(2.))
                .bg(tint(n))
                .hover(|el| el.border_1().border_color(color(theme::STRONG)))
                .hint_with(move || {
                    v_flex()
                        .max_w(px(320.))
                        .gap_1()
                        .child(widgets::block_title(format!(
                            "{} · {}",
                            format::date(day),
                            format::count(n, "zerado", "zerados")
                        )))
                        .children(names.iter().map(|name| {
                            detail(name.clone())
                                .truncate()
                                .text_color(color(theme::TEXT))
                        }))
                        .when(n > 4, |el| el.child(detail(format!("E mais {}", n - 4))))
                })
                .into_any_element()]);
        }
    }
    card(width, CARD)
        .justify_between()
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .child(heading(IconName::Calendar, "Dias com zerados", green))
                .child(detail(format::count(s.days.len(), "dia", "dias"))),
        )
        .child(
            v_flex()
                .gap_1p5()
                .child(
                    h_flex()
                        .ml(px(32.))
                        .children(MONTHS.map(|m| detail(m).flex_1())),
                )
                .child(
                    h_flex()
                        .items_start()
                        .gap(px(3.))
                        .child(
                            v_flex().w(px(29.)).h(px(88.)).justify_between().children(
                                ["Seg", "Qua", "Sex", "Dom"]
                                    .map(|day| detail(day).text_step(theme::LABEL)),
                            ),
                        )
                        .children(weeks),
                ),
        )
        .child(
            h_flex()
                .justify_end()
                .gap_1()
                .child(detail("Menos"))
                .children((0..=3).map(|n| div().size(px(10.)).rounded(px(2.)).bg(tint(n))))
                .child(detail("Mais")),
        )
}

pub(super) fn ranking(
    icon: IconName,
    title: &'static str,
    rows: &[(String, usize)],
    system: bool,
    width: Pixels,
) -> Div {
    let max = rows.first().map_or(1, |r| r.1);
    card(width, CARD)
        .child(heading(icon, title, color(theme::ACCENT)))
        .when(rows.is_empty(), |el| {
            el.child(detail("Sem zerados com esse dado."))
        })
        .children(rows.iter().enumerate().map(|(i, (label, n))| {
            let name = if system {
                systems::label(&label.clone().into())
            } else {
                label.clone().into()
            };
            v_flex()
                .id((title, i))
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .children(system.then(|| widgets::system_icon(label)).flatten())
                        .child(div().flex_1().truncate().child(name))
                        .child(detail(n.to_string())),
                )
                .child(widgets::meter(
                    *n as f32 / max as f32,
                    color(theme::ACCENT).opacity(0.65),
                ))
        }))
}

/// What is left to play now, whatever the year: it stands beside the year as the other side of it.
pub(super) fn backlog(s: &Stats, width: Pixels) -> Div {
    card(width, CARD)
        .child(heading(
            IconName::Clock,
            "Backlog atual",
            color(theme::TEXT),
        ))
        .child(
            div()
                .text_step(theme::HEADING)
                .font_weight(FontWeight::SEMIBOLD)
                .child(if s.timed == 0 {
                    format::count(s.backlog, "jogo", "jogos")
                } else {
                    format!(
                        "≈ {}",
                        format::hours(s.seconds.min(u64::from(u32::MAX - 900)) as u32)
                    )
                }),
        )
        .when(s.backlog > 0, |el| {
            el.child(widgets::meter(
                s.timed as f32 / s.backlog as f32,
                theme::status_color(uroboros_shared::GameStatus::Backlog),
            ))
        })
        .child(detail(if s.backlog == 0 {
            "Nenhum jogo pendente".to_owned()
        } else if s.timed == 0 {
            "Sem estimativas de duração".to_owned()
        } else {
            format!(
                "História principal · {} de {} jogos com estimativa",
                s.timed, s.backlog
            )
        }))
}
