//! The times the game was finished, and what the accounts say of it.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, PlatformGame};

use crate::{
    edit::Edit,
    format,
    state::change,
    theme::{self, color},
    views::{
        finished_form::FinishedForm,
        link::{AccountPicker, LinkDialog},
        platforms::account_details,
    },
    widgets::{Shape, artwork, confirm_removal, panel, section_title, stars, system_tag, tag},
};

pub(super) fn playthroughs(
    game: &Game,
    entries: Vec<FinishedEntry>,
    accounts: &[PlatformGame],
) -> impl IntoElement + use<> {
    let title = game.data.title.clone();
    let is_empty = entries.is_empty();
    v_flex()
        .gap_3()
        .child(section_title(match entries.len() {
            0 => "Ainda não zerado".to_owned(),
            1 => "Zerado 1 vez".to_owned(),
            count => format!("Zerado {count} vezes"),
        }))
        .when(is_empty, |this| {
            this.child(
                div()
                    .text_color(color(theme::MUTED))
                    .child("Quando terminar, registre aqui. Nada é marcado sozinho."),
            )
        })
        .children(
            entries
                .into_iter()
                .map(|entry| playthrough(entry, title.clone(), accounts)),
        )
}

/// One time the game was finished, laid out as a review.
fn playthrough(
    entry: FinishedEntry,
    title: String,
    accounts: &[PlatformGame],
) -> impl IntoElement + use<> {
    let id = entry.id;
    let data = entry.data.clone();
    let game_id = data.game_id;
    let sources = accounts
        .iter()
        .filter(|item| item.finished_id == Some(id))
        .map(|item| {
            let name = format::platform(item.platform);
            let label = if item.playtime_minutes > 0 {
                format!("{name} · {}", format::playtime(item.playtime_minutes))
            } else {
                name.to_owned()
            };
            let item = item.clone();
            h_flex()
                .id(SharedString::from(format!(
                    "source-{id}-{name}-{}",
                    item.external_id
                )))
                .px_1p5()
                .gap_1()
                .rounded(theme::RADIUS_XS)
                .text_xs()
                .text_color(color(theme::ACCENT))
                .bg(color(theme::PRIMARY).opacity(0.18))
                .cursor_pointer()
                .on_click(move |_, window, cx| LinkDialog::open(item.clone(), window, cx))
                .child(Icon::new(IconName::Link).size_3())
                .child(label)
        });
    let days = format::duration(&data).map(format::days);
    let dates = match (data.started_on, data.finished_on) {
        (Some(start), Some(finish)) if start == finish => format::date(finish),
        (Some(start), Some(finish)) => {
            format!("{} a {}", format::date(start), format::date(finish))
        }
        (None, Some(finish)) => format!("Terminado em {}", format::date(finish)),
        (Some(start), None) => format!("Começou em {}", format::date(start)),
        (None, None) => "Sem data".to_owned(),
    };
    let summary = h_flex()
        .flex_1()
        .min_w_0()
        .flex_wrap()
        .gap_3()
        .children(data.rating.map(|rating| stars(rating, px(18.))))
        .child(
            h_flex()
                .gap_1p5()
                .child(
                    Icon::new(IconName::Trophy)
                        .size_4()
                        .text_color(color(theme::ACCENT)),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child("Zerado"),
                ),
        )
        .children(data.platform.map(system_tag))
        .children(sources);
    let link = Button::new(("link-entry", id as u64))
        .ghost()
        .compact()
        .icon(IconName::Link)
        .tooltip("Vincular a um jogo das suas contas")
        .on_click(move |_, window, cx| AccountPicker::open(game_id, Some(id), window, cx));
    let edit = Button::new(("edit-entry", id as u64))
        .ghost()
        .compact()
        .icon(IconName::Pencil)
        .tooltip("Editar")
        .on_click(move |_, window, cx| FinishedForm::open_edit(entry.clone(), window, cx));
    let remove = Button::new(("delete-entry", id as u64))
        .ghost()
        .compact()
        .icon(IconName::Trash)
        .tooltip("Remover dos zerados")
        .on_click(move |_, window, cx| {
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
        });
    let detail = |icon: IconName, text: String| {
        h_flex()
            .gap_1p5()
            .child(Icon::new(icon).size_4())
            .child(text)
    };
    panel()
        .gap_3()
        .child(
            h_flex()
                .gap_1()
                .child(summary)
                .child(link)
                .child(edit)
                .child(remove),
        )
        .when(!data.notes.is_empty(), |this| {
            this.child(div().line_height(relative(1.55)).child(data.notes))
        })
        .child(
            h_flex()
                .gap_4()
                .text_sm()
                .text_color(color(theme::MUTED))
                .child(detail(IconName::CalendarDays, dates))
                .children(days.map(|days| detail(IconName::Clock, days))),
        )
}

pub(super) fn activity(
    game_id: i64,
    games: Vec<PlatformGame>,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let is_empty = games.is_empty();
    let rows: Vec<_> = games
        .into_iter()
        .enumerate()
        .map(|(index, game)| {
            let shape = Shape::of(game.platform);
            let image = artwork(
                &game.name,
                game.image_url.as_deref(),
                game.image_explicit,
                shape,
                shape.row_width(),
                cx,
            );
            h_flex()
                .gap_4()
                .child(image)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            h_flex()
                                .gap_2()
                                .child(
                                    div()
                                        .truncate()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(color(theme::STRONG))
                                        .child(game.name.clone()),
                                )
                                .child(tag(format::platform(game.platform))),
                        )
                        .child(
                            h_flex()
                                .flex_wrap()
                                .gap_x_3()
                                .text_sm()
                                .text_color(color(theme::MUTED))
                                .children(account_details(&game)),
                        ),
                )
                .child(
                    Button::new(("account-link", index))
                        .ghost()
                        .compact()
                        .icon(IconName::Link)
                        .tooltip("Mudar vínculo")
                        .on_click(move |_, window, cx| LinkDialog::open(game.clone(), window, cx)),
                )
        })
        .collect();
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("Nas suas contas"))
                .child(
                    Button::new("link-account")
                        .ghost()
                        .icon(IconName::Link)
                        .label("Vincular conta")
                        .on_click(move |_, window, cx| {
                            AccountPicker::open(game_id, None, window, cx);
                        }),
                ),
        )
        .when(is_empty, |this| {
            this.child(
                div()
                    .text_color(color(theme::MUTED))
                    .child("Nenhum jogo das suas contas está ligado a esse."),
            )
        })
        .when(!is_empty, |this| this.child(panel().children(rows)))
}
