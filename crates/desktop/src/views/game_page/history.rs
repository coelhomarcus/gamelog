//! The user's history with the game, in one place: the accounts that have it, with what each
//! measures, and the times it was finished, newest first, on a line. Each fact is said once: the
//! hours and the last time played are the accounts', how a playthrough went is its own.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, PlatformGame};

use crate::{
    edit::Edit,
    format,
    menu::{Dropdown, Menu, MenuItem},
    state::change,
    theme::{self, TypeScale as _, color},
    views::{
        finished_form::FinishedForm,
        link::{AccountPicker, LinkDialog},
        platforms::account_details,
    },
    widgets::{
        Glassy as _, accent_edge, accent_sheen, confirm_removal, panel, platform_logo,
        section_heading, section_row, sheen, stars, system_tag,
    },
};

/// The mark of a step on the line, and the width the line is drawn under.
const NODE: Pixels = px(28.);

pub(super) fn history(
    game: &Game,
    entries: Vec<FinishedEntry>,
    accounts: Vec<PlatformGame>,
) -> impl IntoElement + use<> {
    let game_id = game.id;
    let title = game.data.title.clone();
    let minutes: i64 = accounts
        .iter()
        .map(|account| account.playtime_minutes)
        .sum();
    let summary = [
        (minutes > 0).then(|| format::playtime(minutes)),
        match entries.len() {
            0 => None,
            1 => Some("zerado 1 vez".to_owned()),
            count => Some(format!("zerado {count} vezes")),
        },
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    let summary = (!summary.is_empty()).then(|| summary.join(" · "));
    let is_empty = entries.is_empty() && accounts.is_empty();
    let rows: Vec<AnyElement> = accounts
        .iter()
        .enumerate()
        .map(|(index, account)| account_row(index, account, &title).into_any_element())
        .collect();
    let count = entries.len();
    let steps: Vec<AnyElement> = entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| {
            playthrough(entry, title.clone(), &accounts, index + 1 == count).into_any_element()
        })
        .collect();
    let has_rows = !rows.is_empty();
    let has_steps = !steps.is_empty();
    crate::motion::draw(move |w, cx| {
        let (_, t) = crate::motion::changed(
            "history-count",
            (rows.len(), count),
            crate::motion::NORMAL,
            w,
            cx,
        );
        crate::grow::grow(
            ("history-block", game_id as u64),
            v_flex()
                .gap_3()
                .opacity(0.65 + t * 0.35)
                .child(section_row(
                    section_heading("Histórico", summary),
                    Some(
                        Button::new("link-account")
                            .glassy()
                            .icon(IconName::Link)
                            .label("Vincular conta")
                            .on_click(move |_, window, cx| {
                                AccountPicker::open(game_id, None, window, cx);
                            })
                            .into_any_element(),
                    ),
                ))
                .when(is_empty, |this| {
                    this.child(
                        div()
                            .text_color(color(theme::MUTED))
                            .child("Nenhuma conta ligada a esse jogo, e nenhum zerado ainda."),
                    )
                })
                .when(!is_empty, |this| {
                    this.child(
                        panel()
                            .p_0()
                            .gap_0()
                            .overflow_hidden()
                            .when(has_rows, |this| {
                                this.child(
                                    v_flex()
                                        .when(has_steps, |this| {
                                            this.border_b_1().border_color(color(theme::BORDER))
                                        })
                                        .children(rows),
                                )
                            })
                            .when(has_steps, |this| {
                                this.child(v_flex().px_4().pt_4().pb_2().children(steps))
                            }),
                    )
                }),
            w,
            cx,
        )
    })
}

/// One account that has the game, and what it measures of it.
fn account_row(index: usize, account: &PlatformGame, title: &str) -> impl IntoElement + use<> {
    let platform = account.platform;
    // Only said when the store knows the game by another name, such as an edition.
    let other_name = (account.name != title).then(|| account.name.clone());
    // The account is its logo; what it measures reads first, the play time above all.
    let mut details = account_details(account).into_iter();
    let first = details.next();
    let rest: Vec<String> = details.collect();
    let item = account.clone();
    let menu = Dropdown::new(
        ("account-menu", index),
        move |is_open| {
            Button::new(("account-menu", index))
                .glassy_open(is_open)
                .compact()
                .icon(IconName::Ellipsis)
                .tooltip("Mais")
        },
        move |_, _| {
            let item = item.clone();
            Menu::new().item(
                MenuItem::new("Mudar vínculo", IconName::Link)
                    .on_click(move |window, cx| LinkDialog::open(item.clone(), window, cx)),
            )
        },
    )
    .anchor(Anchor::TopRight);
    h_flex()
        .gap_3()
        .px_4()
        .py_3()
        .child(
            h_flex()
                .flex_none()
                .size(px(36.))
                .justify_center()
                .rounded(theme::RADIUS_SM)
                .bg(sheen())
                .child(platform_logo(("account-logo", index), platform, px(20.))),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .flex_wrap()
                        .gap_x_2()
                        .text_step(theme::CAPTION)
                        .children(first.map(|first| {
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(first)
                        }))
                        .when(!rest.is_empty(), |this| {
                            this.child(
                                div()
                                    .text_color(color(theme::MUTED))
                                    .child(rest.join(" · ")),
                            )
                        }),
                )
                .children(other_name.map(|name| {
                    div()
                        .truncate()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(name)
                })),
        )
        .child(menu)
}

/// One time the game was finished: a mark on the line, when it ended, how it went and where. When
/// it took more than a day, where it began is a quieter mark under it.
fn playthrough(
    entry: FinishedEntry,
    title: String,
    accounts: &[PlatformGame],
    is_last: bool,
) -> impl IntoElement + use<> {
    let id = entry.id;
    let data = entry.data.clone();
    let game_id = data.game_id;
    let played_on: Vec<_> = accounts
        .iter()
        .filter(|account| account.finished_id == Some(id))
        .map(|account| account.platform)
        .collect();
    // On what its version was made for, the system says it all.
    let elsewhere = (data.played_on.clone()).filter(|on| data.platform.as_ref() != Some(on));
    let headline = match (data.started_on, data.finished_on) {
        (_, Some(finish)) => format!("Zerado em {}", format::date(finish)),
        (Some(start), None) => format!("Começou em {}", format::date(start)),
        (None, None) => "Zerado, sem data".to_owned(),
    };
    let began = match (data.started_on, data.finished_on) {
        (Some(start), Some(finish)) if start != finish => Some(format::date(start)),
        _ => None,
    };
    let took = format::duration(&data).map(|days| format!("em {}", format::days(days)));
    let edit = Button::new(("edit-entry", id as u64))
        .glassy()
        .compact()
        .icon(IconName::Pencil)
        .tooltip("Editar")
        .on_click(move |_, window, cx| FinishedForm::open_edit(entry.clone(), window, cx));
    let more = Dropdown::new(
        ("entry-menu", id as u64),
        move |is_open| {
            Button::new(("entry-menu", id as u64))
                .glassy_open(is_open)
                .compact()
                .icon(IconName::Ellipsis)
                .tooltip("Mais")
        },
        move |_, _| {
            let title = title.clone();
            Menu::new()
                .min_w(px(240.))
                .item(
                    MenuItem::new("Vincular a uma conta", IconName::Link).on_click(
                        move |window, cx| {
                            AccountPicker::open(game_id, Some(id), window, cx);
                        },
                    ),
                )
                .separator()
                .item(
                    MenuItem::new("Remover dos zerados", IconName::Trash)
                        .on_click(move |window, cx| remove(id, &title, window, cx)),
                )
        },
    )
    .anchor(Anchor::TopRight);
    let has_tail = began.is_some() || !is_last;
    let step = h_flex()
        .items_stretch()
        .gap_3()
        .child(
            v_flex()
                .flex_none()
                .w(NODE)
                .items_center()
                .child(node(IconName::Trophy, true))
                .when(has_tail, |this| this.child(rail())),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .pb_4()
                .child(
                    h_flex()
                        .gap_3()
                        .min_h(NODE)
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .child(headline),
                        )
                        .children(data.rating.map(|rating| stars(rating, px(16.))))
                        .child(div().flex_1())
                        .child(edit)
                        .child(more),
                )
                .when(
                    !played_on.is_empty()
                        || took.is_some()
                        || data.platform.is_some()
                        || elsewhere.is_some(),
                    |this| {
                        this.child(
                            h_flex()
                                .gap_2()
                                .text_step(theme::CAPTION)
                                .text_color(color(theme::MUTED))
                                .children(data.platform.clone().map(system_tag))
                                .children(elsewhere.clone().map(|system| {
                                    h_flex()
                                        .gap_1p5()
                                        .child("jogado em")
                                        .child(system_tag(system))
                                }))
                                .children(played_on.iter().enumerate().map(|(n, platform)| {
                                    platform_logo(
                                        ("played-on", id as usize * 8 + n),
                                        *platform,
                                        px(15.),
                                    )
                                }))
                                .children(took.clone()),
                        )
                    },
                )
                .when(!data.notes.is_empty(), |this| {
                    this.child(
                        div()
                            .pt_1()
                            .line_height(relative(1.55))
                            .child(data.notes.clone()),
                    )
                }),
        );
    v_flex().child(step).children(began.map(|began| {
        h_flex()
            .items_stretch()
            .gap_3()
            .child(
                v_flex()
                    .flex_none()
                    .w(NODE)
                    .items_center()
                    .child(node(IconName::Play, false))
                    .when(!is_last, |this| this.child(rail())),
            )
            .child(
                h_flex()
                    .min_h(NODE)
                    .pb_4()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child(format!("Começou em {began}")),
            )
    }))
}

/// A mark on the line: filled for what was done, hollow for where it began.
fn node(icon: IconName, is_done: bool) -> Div {
    h_flex()
        .flex_none()
        .size(NODE)
        .justify_center()
        .rounded_full()
        .when(is_done, |this| {
            this.border_1()
                .border_color(accent_edge())
                .bg(accent_sheen())
                .text_color(color(theme::ACCENT))
        })
        .when(!is_done, |this| {
            this.border_1()
                .border_color(color(theme::BORDER))
                .text_color(color(theme::MUTED))
        })
        .child(Icon::new(icon).size_3p5())
}

/// What joins one mark to the next.
fn rail() -> Div {
    div()
        .flex_1()
        .min_h(px(12.))
        .w(theme::HAIRLINE)
        .mt_1()
        .bg(color(theme::BORDER))
}

fn remove(id: i64, title: &str, window: &mut Window, cx: &mut App) {
    confirm_removal(
        "Remover dos zerados?",
        format!("{title} continua no catálogo, só esse registro é apagado."),
        window,
        cx,
        move |window, cx| {
            change(window, cx, "Registro removido", move |api| async move {
                api.delete_finished(id)
                    .await
                    .map(|()| Edit::FinishedRemoved(id))
            });
        },
    );
}
