//! The personal page. Pins and targets belong to the local profile, counts to the live catalogue.
mod stats;
use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, WindowExt as _, h_flex, input::Input, scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Game;

use super::{game_form::text_input, page_head, profile_settings::change};
use crate::{
    format,
    hint::Hint as _,
    motion, profile,
    state::{AppState, SettingsTab, notify_error},
    theme::{self, TypeScale as _, color},
    widgets::{self, Button, Glassy as _, panel, section_title},
};
use stats::Stats;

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

fn metric(label: &'static str, value: String, icon: IconName, tint: Hsla) -> impl IntoElement {
    v_flex()
        .id(label)
        .flex_1()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .child(Icon::new(icon).size(px(15.)).text_color(tint))
                .child(detail(label)),
        )
        .child(
            div()
                .text_step(theme::HEADING)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(motion::counter(value)),
        )
}

fn target(year: i32, n: usize, goal: Option<u32>) -> Div {
    let goal = goal.filter(|n| *n > 0);
    let done = goal.is_some_and(|g| n >= g as usize);
    let tint = color(if done { theme::GOLD } else { theme::SUCCESS });
    let message = match goal {
        Some(g) if done => format!("Meta alcançada · {n} de {g} zerados"),
        Some(g) => format!("{n} de {g} zerados · {}%", n * 100 / g as usize),
        None => "Defina quantos zerados quer registrar.".into(),
    };
    h_flex()
        .gap_3()
        .child(Icon::new(IconName::Trophy).size(px(20.)).text_color(tint))
        .child(
            v_flex()
                .flex_1()
                .gap_1()
                .child(
                    h_flex()
                        .justify_between()
                        .gap_2()
                        .child(section_title(format!("Meta de {year}")))
                        .child(detail(message)),
                )
                .child(widgets::meter(
                    goal.map_or(0., |g| (n as f32 / g as f32).min(1.)),
                    tint,
                )),
        )
        .child(
            Button::new("target")
                .glassy()
                .icon(if goal.is_some() {
                    IconName::Pencil
                } else {
                    IconName::Plus
                })
                .label(if goal.is_some() {
                    "Editar meta"
                } else {
                    "Definir meta"
                })
                .on_click(move |_, w, cx| goal_editor(year, goal, w, cx)),
        )
}

fn favorites(me: &profile::Profile, cx: &mut App) -> Div {
    let mut cards = Vec::new();
    for &(id, date) in &me.favorites {
        let Some(game) = AppState::get(cx).game(id).filter(|g| g.created_at == date) else {
            continue;
        };
        let data = game.data.clone();
        cards.push(
            v_flex()
                .id(("favorite", id as u64))
                .relative()
                .flex_none()
                .w(px(94.))
                .gap_1()
                .cursor_pointer()
                .child(widgets::cover(&data, px(94.), cx))
                .child(
                    div()
                        .absolute()
                        .top_1()
                        .right_1()
                        .size(px(24.))
                        .rounded(theme::RADIUS_SM)
                        .bg(color(theme::BACKGROUND).opacity(0.9))
                        .child(
                            Button::new("unpin")
                                .glassy()
                                .size(px(24.))
                                .p_0()
                                .child(
                                    Icon::new(IconName::StarFill)
                                        .size(px(14.))
                                        .text_color(color(theme::GOLD)),
                                )
                                .tooltip("Desafixar do perfil")
                                .on_click(move |_, w, cx| {
                                    cx.stop_propagation();
                                    toggle(id, w, cx)
                                }),
                        ),
                )
                .child(
                    div()
                        .truncate()
                        .text_step(theme::CAPTION)
                        .child(data.title.clone()),
                )
                .hint(data.title)
                .on_click(move |_, _, cx| AppState::open_game(id, cx)),
        );
    }
    panel().flex_none().gap_3()
        .child(h_flex().gap_2().child(Icon::new(IconName::StarFill).text_color(color(theme::GOLD)).size(px(16.)))
        .child(section_title("Favoritos")).child(detail(cards.len().to_string())))
        .when(cards.is_empty(),|el| el.child(detail("Use a estrela na página de um jogo ou clique com o botão direito na capa para fixá-lo aqui.")))
        .when(!cards.is_empty(),|el|el.child(h_flex().id("favorite-covers").overflow_x_scroll().gap_3().pb_1().children(cards)))
}

fn bar(id: &'static str, n: usize, peak: usize, tint: Hsla) -> impl IntoElement {
    div()
        .id(id)
        .w(px(9.))
        .flex_none()
        .child(motion::draw(move |w, cx| {
            let h = motion::value(
                "height",
                n as f32 / peak.max(1) as f32,
                motion::EMPHASIS,
                w,
                cx,
            );
            div()
                .w_full()
                .h(px(84. * h + 2.))
                .rounded(theme::RADIUS_XS)
                .bg(if h == 0. { color(theme::BORDER) } else { tint })
        }))
}
const MONTHS: [&str; 12] = [
    "Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov", "Dez",
];
fn charts(s: &Stats) -> Div {
    let max = s
        .added
        .iter()
        .chain(&s.finished)
        .copied()
        .max()
        .unwrap_or_default();
    let legend = |label: &str, n: usize, tint: Hsla| {
        h_flex()
            .gap_1()
            .child(div().size(px(8.)).rounded_full().bg(tint))
            .child(detail(format!("{n} {label}")))
    };
    let added = color(theme::PRIMARY);
    let finished = color(theme::SUCCESS);
    let month_chart = panel()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(section_title("Atividade mensal"))
        .child(
            h_flex()
                .gap_4()
                .child(legend("adicionados", s.added.iter().sum(), added))
                .child(legend("zerados", s.finished.iter().sum(), finished)),
        )
        .child(
            h_flex().children(MONTHS.into_iter().enumerate().map(|(i, name)| {
                let a = s.added[i];
                let f = s.finished[i];
                v_flex()
                    .id(("month", i))
                    .flex_1()
                    .items_center()
                    .gap_1()
                    .child(
                        h_flex()
                            .h(px(90.))
                            .items_end()
                            .gap_1()
                            .child(bar("added", a, max, added))
                            .child(bar("finished", f, max, finished)),
                    )
                    .child(detail(name))
                    .hint(format!("{name} · {a} adicionados · {f} zerados"))
            })),
        );
    let peak = s.ratings.iter().copied().max().unwrap_or_default();
    let ratings = panel()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(section_title("Distribuição de notas"))
        .child(detail(format::count(
            s.ratings.iter().sum(),
            "avaliação",
            "avaliações",
        )))
        .child(
            h_flex().children(s.ratings.iter().copied().enumerate().map(|(i, n)| {
                let label = (i + 1).to_string();
                v_flex()
                    .id(("score", i))
                    .flex_1()
                    .items_center()
                    .gap_1()
                    .child(h_flex().h(px(90.)).items_end().child(bar(
                        "score",
                        n,
                        peak,
                        color(theme::GOLD),
                    )))
                    .child(detail(label.clone()))
                    .hint(format!(
                        "Nota {label} · {}",
                        format::count(n, "avaliação", "avaliações")
                    ))
            })),
        );
    h_flex()
        .flex_none()
        .gap_4()
        .child(month_chart)
        .child(ratings)
}

fn calendar(s: &Stats, year: i32) -> Div {
    let mut weeks = Vec::new();
    for day in (1..=366).filter_map(|n| NaiveDate::from_yo_opt(year, n)) {
        let row = day.weekday().num_days_from_monday();
        if weeks.is_empty() || row == 0 {
            weeks.push(v_flex().flex_1().gap(px(3.)).pt(px(row as f32 * 13.)));
        }
        let n = s.days.get(&day).copied().unwrap_or_default();
        let tint = if n == 0 {
            color(theme::BORDER)
        } else {
            color(theme::SUCCESS).opacity((0.4 + 0.2 * n as f32).min(1.))
        };
        if let Some(week) = weeks.pop() {
            weeks.push(
                week.child(
                    div()
                        .id(("day", day.ordinal() as usize))
                        .h(px(10.))
                        .w_full()
                        .rounded(px(2.))
                        .bg(tint)
                        .hint(format!(
                            "{} · {}",
                            day.format("%d/%m"),
                            format::count(n, "zerado", "zerados")
                        )),
                ),
            );
        }
    }
    panel()
        .flex_none()
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("Dias com zerados"))
                .child(detail(format::count(s.days.len(), "dia", "dias"))),
        )
        .child(
            v_flex()
                .gap_1()
                .child(h_flex().children(MONTHS.map(|m| detail(m).flex_1())))
                .child(h_flex().items_start().gap(px(3.)).children(weeks)),
        )
        .when(s.undated > 0, |el| {
            el.child(detail(format!(
                "Fora das estatísticas anuais · {} sem data de conclusão",
                format::count(s.undated, "registro", "registros")
            )))
        })
}

fn ranking(title: &'static str, rows: Vec<(String, usize)>) -> Div {
    v_flex()
        .flex_1()
        .min_w_0()
        .gap_2()
        .child(section_title(title))
        .when(rows.is_empty(), |el| {
            el.child(detail("Sem zerados com esse dado."))
        })
        .children(rows.into_iter().map(|(label, n)| {
            h_flex()
                .justify_between()
                .gap_2()
                .child(div().truncate().child(label))
                .child(detail(n.to_string()))
        }))
}

pub fn render(w: &mut Window, cx: &mut App) -> AnyElement {
    let today = Local::now().year();
    let selected = w.use_keyed_state("stats-year", cx, |_, _| today);
    let year = *selected.read(cx);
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
    let state = AppState::get(cx);
    let me = profile::current(&state.config);
    let shown = profile::shown(&me, &state.profiles);
    let s = Stats::new(&state.library, year);
    let total = format::count(state.library.finished.len(), "zerado", "zerados");
    let n = s.finished.iter().sum();
    let picture = widgets::profile_picture(&shown, cx);
    let header = h_flex()
        .id("profile-header")
        .gap_4()
        .flex_none()
        .child(div().size(page_head::SUMMARY).child(picture))
        .child(page_head::names(shown.name, format!("{total} no diário")))
        .child(
            Button::new("edit")
                .glassy()
                .icon(IconName::Pencil)
                .label("Editar perfil")
                .on_click(|_, _, cx| AppState::open_settings(SettingsTab::Profile, cx)),
        );
    let body = v_flex()
        .flex_none()
        .px(px(32.))
        .py_6()
        .gap_4()
        .child(header)
        .child(favorites(&me, cx))
        .child(
            h_flex()
                .justify_between()
                .child(section_title("Estatísticas pessoais"))
                .child(
                    h_flex()
                        .gap_3()
                        .child(arrow(-1, IconName::ChevronLeft, "Ano anterior"))
                        .child(
                            div()
                                .id("year-value")
                                .w(px(48.))
                                .text_center()
                                .child(motion::counter(year.to_string())),
                        )
                        .child(arrow(1, IconName::ChevronRight, "Próximo ano")),
                ),
        )
        .child(
            panel()
                .flex_none()
                .child(
                    h_flex()
                        .child(metric(
                            "Zerados",
                            format!("{n}"),
                            IconName::Trophy,
                            color(theme::SUCCESS),
                        ))
                        .child(metric(
                            "Jogos diferentes",
                            s.titles.to_string(),
                            IconName::Gamepad2,
                            color(theme::PRIMARY),
                        ))
                        .child(metric(
                            "Adicionados",
                            s.added.iter().sum::<usize>().to_string(),
                            IconName::Plus,
                            color(theme::MUTED),
                        ))
                        .child(metric(
                            "Nota média de 10",
                            s.average(),
                            IconName::StarFill,
                            color(theme::GOLD),
                        )),
                )
                .child(div().h(px(1.)).bg(color(theme::BORDER)))
                .child(target(year, n, me.goals.get(&year).copied())),
        )
        .child(charts(&s))
        .child(calendar(&s, year))
        .child(
            panel().flex_none().child(
                h_flex()
                    .items_start()
                    .gap_6()
                    .child(ranking("Zerados por sistema", s.platforms))
                    .child(ranking("Desenvolvedoras", s.developers))
                    .child(
                        v_flex()
                            .flex_1()
                            .gap_2()
                            .child(section_title("Backlog atual"))
                            .child(if s.backlog == 0 {
                                "Nenhum jogo pendente".into()
                            } else if s.timed == 0 {
                                "Sem estimativas".into()
                            } else {
                                format!(
                                    "≈ {} de história principal",
                                    format::hours(s.seconds.min(u64::from(u32::MAX - 900)) as u32)
                                )
                            })
                            .child(detail(format!(
                                "Estimativas para {} de {} jogos",
                                s.timed, s.backlog
                            ))),
                    ),
            ),
        );
    v_flex()
        .id("profile-page")
        .size_full()
        .overflow_y_scrollbar()
        .child(body)
        .into_any_element()
}
