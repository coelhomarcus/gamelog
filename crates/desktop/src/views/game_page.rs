//! Everything about one game.

use gamelog_shared::{FinishedEntry, Game, PlatformGame};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    images::{self, ImageSize},
    state::{AppState, change},
    theme::{self, color},
    views::{
        artwork_picker::ArtworkPicker, finished_form::FinishedForm, game_form::GameForm,
        game_form::text_input, search_panel::SearchPanel,
    },
    widgets::{
        confirm_removal, cover, empty_state, rating_badge, section_title, status_badge, tag,
    },
};

const HERO_HEIGHT: Pixels = px(250.);

pub fn render(id: i64, _: &mut Window, cx: &mut App) -> AnyElement {
    let state = AppState::get(cx);
    let Some(game) = state.game(id).cloned() else {
        return empty_state(
            IconName::Ghost,
            "Jogo não encontrado",
            "Ele pode ter sido removido do catálogo.",
        )
        .child(back_button())
        .into_any_element();
    };
    let finished: Vec<FinishedEntry> = state.finished_of(id).cloned().collect();
    let platforms: Vec<PlatformGame> = state.platform_games_of(id).cloned().collect();

    v_flex()
        .size_full()
        .overflow_y_scrollbar()
        // Keeps the scroll position of one game from leaking into the next.
        .id(("game-page", id as u64))
        .child(hero(&game, cx))
        .child(
            h_flex()
                .flex_none()
                .items_start()
                .gap_8()
                .px_8()
                .pb_10()
                .mt(px(-110.))
                .child(cover(&game.data, px(200.), cx).shadow_lg())
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_6()
                        .child(heading(&game))
                        .child(actions(&game, !finished.is_empty()))
                        .child(playthroughs(&game, finished))
                        .children(activity(platforms))
                        .children(text_section("Observação", Some(&game.data.notes)))
                        .children(text_section("Sobre", game.data.summary.as_ref())),
                ),
        )
        .into_any_element()
}

fn back_button() -> Button {
    Button::new("back")
        .icon(IconName::ArrowLeft)
        .label("Voltar")
        .on_click(|_, _, cx| AppState::back(cx))
}

fn hero(game: &Game, cx: &mut App) -> impl IntoElement {
    let image = game
        .data
        .hero_url
        .as_deref()
        .and_then(|url| images::load(url, ImageSize::Hero, cx));
    let background = color(theme::BACKGROUND);
    div()
        .relative()
        .flex_none()
        .w_full()
        .h(HERO_HEIGHT)
        .overflow_hidden()
        .bg(color(theme::SURFACE))
        .children(image.map(|image| {
            img(image)
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
        }))
        // The title sits on the lower part of the banner and must stay readable.
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.,
            linear_color_stop(background.opacity(0.15), 0.),
            linear_color_stop(background, 1.),
        )))
        .child(div().absolute().top_4().left_8().child(back_button()))
}

fn heading(game: &Game) -> impl IntoElement {
    let data = &game.data;
    let details: Vec<String> = data
        .developer
        .clone()
        .into_iter()
        .chain(data.release_date.map(format::date))
        .collect();
    v_flex()
        .h(px(110.))
        .justify_end()
        .gap_1()
        .child(
            div()
                .text_size(px(28.))
                .line_height(px(34.))
                .font_weight(FontWeight::SEMIBOLD)
                .line_clamp(2)
                .child(data.title.clone()),
        )
        .child(
            h_flex()
                .gap_3()
                .text_color(color(theme::MUTED))
                .children((!details.is_empty()).then(|| details.join(", ")))
                .children(data.status.map(status_badge))
                .children(data.platform.clone().map(tag))
                .children(data.genres.iter().take(4).cloned().map(tag)),
        )
}

fn actions(game: &Game, finished_before: bool) -> impl IntoElement {
    let id = game.id;
    let (edit, artwork, metadata) = (game.data.clone(), game.data.clone(), game.clone());
    let title = game.data.title.clone();
    h_flex()
        .flex_wrap()
        .gap_2()
        .child(
            Button::new("finish")
                .primary()
                .icon(IconName::Trophy)
                .label(if finished_before {
                    "Zerei de novo"
                } else {
                    "Marcar como zerado"
                })
                .on_click(move |_, window, cx| FinishedForm::open_new(Some(id), window, cx)),
        )
        .child(
            Button::new("edit")
                .icon(IconName::Pencil)
                .label("Editar")
                .on_click(move |_, window, cx| GameForm::open_edit(id, edit.clone(), window, cx)),
        )
        .child(
            Button::new("metadata")
                .icon(IconName::Database)
                .label("Buscar informações")
                .on_click(move |_, window, cx| open_metadata_search(metadata.clone(), window, cx)),
        )
        .child(
            Button::new("artwork")
                .icon(IconName::Image)
                .label("Trocar imagens")
                .on_click(move |_, window, cx| {
                    ArtworkPicker::open(id, artwork.clone(), window, cx);
                }),
        )
        .child(
            Button::new("delete")
                .ghost()
                .icon(IconName::Trash)
                .tooltip("Remover do catálogo")
                .on_click(move |_, window, cx| {
                    let finished = AppState::get(cx).finished_of(id).count();
                    let description = if finished == 0 {
                        "O jogo sai do catálogo. Não dá para desfazer.".to_owned()
                    } else {
                        format!(
                            "O jogo sai do catálogo, junto com {} em Jogos Zerados. Não dá para desfazer.",
                            format::count(finished, "registro", "registros")
                        )
                    };
                    confirm_removal(
                        format!("Remover {title}?"),
                        description,
                        window,
                        cx,
                        move |window, cx| {
                            AppState::back(cx);
                            change(window, cx, "Jogo removido", move |api| async move {
                                api.delete_game(id).await
                            });
                        },
                    );
                }),
        )
}

/// Replaces the metadata of `game` with a result the user picks. The title stays.
fn open_metadata_search(game: Game, window: &mut Window, cx: &mut App) {
    let query = game.data.title.clone();
    let query = text_input(&query, "Título do jogo ou da visual novel", window, cx);
    let panel = cx.new(|cx| {
        SearchPanel::new(
            query,
            "Usar este",
            false,
            move |result, window, cx| {
                let mut input = game.data.clone();
                result.apply_to(&mut input);
                let id = game.id;
                window.close_dialog(cx);
                change(
                    window,
                    cx,
                    "Informações atualizadas",
                    move |api| async move { api.update_game(id, input).await },
                );
            },
            cx,
        )
        .with_input()
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("Buscar informações")
            .w(px(860.))
            .child(div().h(px(540.)).child(panel.clone()))
    });
}

fn playthroughs(game: &Game, entries: Vec<FinishedEntry>) -> impl IntoElement {
    let title = game.data.title.clone();
    let is_empty = entries.is_empty();
    v_flex()
        .gap_2()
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
                .map(|entry| playthrough(entry, title.clone())),
        )
}

fn playthrough(entry: FinishedEntry, title: String) -> impl IntoElement {
    let id = entry.id;
    let data = entry.data.clone();
    let dates = match (data.started_on, data.finished_on) {
        (Some(start), Some(finish)) if start == finish => format::date(finish),
        (Some(start), Some(finish)) => {
            format!("{} a {}", format::date(start), format::date(finish))
        }
        (None, Some(finish)) => format!("Terminado em {}", format::date(finish)),
        (Some(start), None) => format!("Começou em {}", format::date(start)),
        (None, None) => "Sem data".to_owned(),
    };
    let days = data
        .started_on
        .zip(data.finished_on)
        .and_then(|(start, finish)| format::days_between(start, finish))
        .map(|days| format::count(days as usize, "dia", "dias"));
    h_flex()
        .gap_3()
        .p_3()
        .rounded(px(8.))
        .bg(color(theme::SURFACE))
        .child(
            Icon::new(IconName::Trophy)
                .size_4()
                .text_color(color(theme::AMBER)),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(dates)
                        .children(
                            days.map(|days| div().text_color(color(theme::MUTED)).child(days)),
                        )
                        .children(data.platform.map(tag))
                        .children(data.rating.map(rating_badge)),
                )
                .when(!data.notes.is_empty(), |this| {
                    this.child(div().text_color(color(theme::MUTED)).child(data.notes))
                }),
        )
        .child(
            Button::new(("edit-entry", id as u64))
                .ghost()
                .compact()
                .icon(IconName::Pencil)
                .tooltip("Editar")
                .on_click(move |_, window, cx| FinishedForm::open_edit(entry.clone(), window, cx)),
        )
        .child(
            Button::new(("delete-entry", id as u64))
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
                                api.delete_finished(id).await
                            });
                        },
                    );
                }),
        )
}

fn activity(games: Vec<PlatformGame>) -> Option<impl IntoElement> {
    if games.is_empty() {
        return None;
    }
    Some(
        v_flex()
            .gap_2()
            .child(section_title("Nas suas contas"))
            .children(games.into_iter().map(|game| {
                h_flex()
                    .gap_3()
                    .child(tag(format::platform(game.platform)))
                    .child(format::playtime(game.playtime_minutes))
                    .children(game.trophy_progress.map(|progress| {
                        div()
                            .text_color(color(theme::MUTED))
                            .child(format!("{progress}% dos troféus"))
                    }))
                    .children(game.last_played_at.map(|date| {
                        div()
                            .text_color(color(theme::MUTED))
                            .child(format!("Última vez em {}", format::date(date.date_naive())))
                    }))
            })),
    )
}

fn text_section(title: &'static str, text: Option<&String>) -> Option<impl IntoElement> {
    let text = text.filter(|text| !text.trim().is_empty())?.clone();
    Some(
        v_flex()
            .gap_2()
            .max_w(px(720.))
            .child(section_title(title))
            .child(
                div()
                    .line_height(relative(1.55))
                    .text_color(color(theme::MUTED))
                    .child(text),
            ),
    )
}
