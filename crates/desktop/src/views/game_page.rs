//! Everything about one game.

use gamelog_shared::{
    Achievement, AchievementSet, FinishedEntry, Game, GameStatus, Kinship, Platform, PlatformGame,
    Reviews, StorePrice, TimeSource, TrophyGrade,
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, Theme, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::Subject,
    format,
    images::{self, ImageSize, Picture},
    shell::page_width,
    state::{Achievements, AppState, Loaded, Lookup, Presentation, Route, Translated, change},
    theme::{self, color},
    views::{
        artwork_picker::ArtworkPicker,
        finished_form::FinishedForm,
        friends,
        gallery::{self, open_viewer},
        game_form::GameForm,
        game_form::text_input,
        link::{AccountPicker, LinkDialog},
        platforms::account_details,
        search_panel::SearchPanel,
        tiles::PAGE_PADDING,
        wish_dialog,
    },
    widgets::{
        Backdrop, ICON_BUTTON, ICON_BUTTON_XS, Shape, artwork, aspect_ratio, backdrop, choice,
        choices, confirm_removal, cover, discount_badge, empty_state, icon_only, no_art, panel,
        placeholder, refresh_button, section_title, stars, system_tag, tag,
    },
};

const HERO_MIN_HEIGHT: Pixels = px(340.);
/// The part of the window height the banner takes.
const HERO_SHARE: f32 = 0.5;
/// How far the content climbs over the banner.
const OVERLAP: Pixels = px(170.);
const SIDE_WIDTH: Pixels = px(248.);
/// From this width of the page on, the facts get a column of their own.
const WIDE_PAGE: Pixels = px(1012.);

pub fn render(id: i64, window: &mut Window, cx: &mut App) -> AnyElement {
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
    let accounts: Vec<PlatformGame> = state.platform_games_of(id).cloned().collect();
    let lookup = state.time_lookups.get(&id).cloned();
    let price = state.price_of(&game).cloned();
    // A game Steam sells gets a placeholder until the prices arrive.
    let price_pending = price.is_none() && state.prices_pending && game.data.steam_app_id.is_some();
    let achievements = state.achievements.get(&id).cloned();
    let presentation = state.presentations.get(&Subject::Game(id)).cloned();
    let steam_app = state.steam_app_of(id);
    let similar: Vec<(Game, Kinship)> = match state.similar.get(&id) {
        Some(Loaded::Ready(found)) => found
            .iter()
            .filter_map(|similar| Some((state.game(similar.game_id)?.clone(), similar.kinship)))
            .collect(),
        _ => vec![],
    };
    let reviews = match &presentation {
        Some(Presentation::Ready(showcase)) => showcase.reviews.clone(),
        _ => None,
    };
    let page_width = page_width(window, cx);
    let is_wide = page_width >= WIDE_PAGE;
    let text_width = text_column_width(page_width, is_wide);
    let achievement_columns = achievement_columns(text_width);

    let text = v_flex()
        .flex_1()
        .min_w_0()
        .gap_8()
        .children(about_section(
            id,
            game.data.summary.as_ref(),
            text_width,
            window,
            cx,
        ))
        .children(presentation.and_then(|entry| screenshots(id, entry, text_width, cx)))
        .child(playthroughs(&game, finished.clone(), &accounts))
        .children(
            achievements.map(|entry| achievements_section(id, entry, achievement_columns, cx)),
        )
        .children(text_section(
            id,
            "Anotações",
            Some(&game.data.notes),
            Around::default(),
            text_width,
            window,
            cx,
        ))
        .child(activity(id, accounts, cx))
        .children(similar_section(similar, cx));
    let facts = facts(&game)
        .children(price.map(steam_price))
        .when(price_pending, |this| this.child(price_placeholder()))
        .children(reviews.map(steam_reviews))
        .child(time_to_beat(&game, lookup))
        .children(friends::owners(steam_app, cx));

    v_flex()
        .size_full()
        .overflow_y_scrollbar()
        // Keeps the scroll position of one game from leaking into the next.
        .id(("game-page", id as u64))
        .child(hero(&game, window, cx))
        .child(
            h_flex()
                .flex_none()
                .items_start()
                .gap_8()
                .px(PAGE_PADDING)
                .pb_10()
                .mt(-OVERLAP)
                .child(side(&game, &finished, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_6()
                        .child(heading(&game))
                        .child(if is_wide {
                            h_flex()
                                .items_start()
                                .gap_10()
                                .child(text)
                                .child(facts.flex_none().w(px(210.)))
                        } else {
                            v_flex().gap_8().child(facts).child(text)
                        }),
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

fn hero(game: &Game, window: &Window, cx: &mut App) -> impl IntoElement + use<> {
    let black = color(theme::BACKGROUND);
    let width = page_width(window, cx);
    // Only the window decides the height. Taken from the image, the page would jump down as
    // soon as it loaded.
    let height = (window.viewport_size().height * HERO_SHARE).max(HERO_MIN_HEIGHT);
    let backdrop_state = backdrop(&game.data, cx);
    let loading = matches!(backdrop_state, Some(Backdrop::Loading));
    let art = match backdrop_state {
        // The art takes the whole width and starts at its top, where the faces are. Whatever
        // does not fit is at the bottom, already faded into the page.
        Some(Backdrop::Banner(image)) => {
            let whole = width / aspect_ratio(&image);
            Some((image, whole.max(height)))
        }
        Some(Backdrop::Blur(image)) => Some((image, height)),
        Some(Backdrop::Loading) | None => None,
    };
    div()
        .relative()
        .flex_none()
        .w_full()
        .h(height)
        .overflow_hidden()
        .bg(no_art())
        .when(loading, |this| {
            this.child(
                placeholder()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_none(),
            )
        })
        .children(art.map(|(image, height)| {
            img(image)
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(height)
                .object_fit(ObjectFit::Cover)
        }))
        // The title sits on the lower part of the banner and must stay readable.
        .child(div().absolute().inset_0().bg(linear_gradient(
            90.,
            linear_color_stop(black.opacity(0.45), 0.),
            linear_color_stop(black.opacity(0.), 0.7),
        )))
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.,
            linear_color_stop(black.opacity(0.), 0.3),
            linear_color_stop(black, 1.),
        )))
        .child(
            div()
                .absolute()
                .top_5()
                .left(PAGE_PADDING)
                .child(back_button()),
        )
}

fn heading(game: &Game) -> impl IntoElement + use<> {
    let data = &game.data;
    let fact = |label: &'static str, value: String| {
        h_flex().gap_1p5().child(label).child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(value),
        )
    };
    v_flex()
        .h(OVERLAP - px(20.))
        .justify_end()
        .gap_2()
        .child(
            div()
                .text_size(px(38.))
                .line_height(px(44.))
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .line_clamp(2)
                .child(data.title.clone()),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .text_base()
                .children(
                    data.release_date
                        .map(|date| fact("Lançado em", format::date(date))),
                )
                .children(
                    data.developer
                        .clone()
                        .map(|developer| fact("por", developer)),
                ),
        )
}

/// The cover and everything the user does with the game.
fn side(game: &Game, finished: &[FinishedEntry], cx: &mut App) -> impl IntoElement + use<> {
    let id = game.id;
    // The latest opinion is the one that counts.
    let rating = finished.iter().find_map(|entry| entry.data.rating);
    let image = cover(&game.data, SIDE_WIDTH, cx).shadow_lg();
    v_flex()
        .flex_none()
        .w(SIDE_WIDTH)
        .gap_3()
        .child(image)
        .child(
            panel()
                .p_3()
                .child(
                    Button::new("finish")
                        .primary()
                        .w_full()
                        .icon(IconName::Trophy)
                        .label(if finished.is_empty() {
                            "Registrar zerado"
                        } else {
                            "Zerei de novo"
                        })
                        .on_click(move |_, window, cx| {
                            FinishedForm::open_new(id, window, cx);
                        }),
                )
                .child(
                    v_flex()
                        .items_center()
                        .gap_1p5()
                        .child(stars(rating.unwrap_or(0), px(26.)))
                        .child(div().text_xs().text_color(color(theme::MUTED)).child(
                            match rating {
                                Some(rating) => format!("Sua nota: {rating} de 10"),
                                None => "Sem nota".to_owned(),
                            },
                        )),
                )
                .child(div().h(px(1.)).bg(color(theme::BORDER)))
                .child(status_picker(game)),
        )
        .child(tools(game))
}

/// Changes the status in one click. Clicking the current one clears it.
fn status_picker(game: &Game) -> impl IntoElement + use<> {
    let id = game.id;
    let current = game.data.status;
    h_flex()
        .justify_between()
        .children(GameStatus::ALL.into_iter().map(|status| {
            let selected = current == Some(status);
            let mut input = game.data.clone();
            input.status = (!selected).then_some(status);
            let tint = theme::status_color(status);
            v_flex()
                .id(status.as_str())
                .flex_1()
                .py_1p5()
                .gap_1()
                .items_center()
                .rounded(px(8.))
                .cursor_pointer()
                .text_color(color(theme::MUTED))
                .when(selected, |this| {
                    this.bg(tint.opacity(0.16)).text_color(tint)
                })
                .hover(|this| this.bg(color(theme::RAISED)).text_color(tint))
                .tooltip(move |window, cx| {
                    let hint = if selected {
                        "Tirar a situação"
                    } else {
                        format::status(status)
                    };
                    Tooltip::new(hint).build(window, cx)
                })
                .on_click(move |_, window, cx| {
                    let input = input.clone();
                    change(window, cx, "Situação atualizada", move |api| async move {
                        api.update_game(id, input).await
                    });
                })
                .child(Icon::new(status_icon(status)).size_5())
                .child(
                    div()
                        .text_size(px(10.))
                        .line_height(px(12.))
                        .whitespace_nowrap()
                        .child(format::status(status)),
                )
        }))
}

fn status_icon(status: GameStatus) -> IconName {
    match status {
        GameStatus::Playing => IconName::Play,
        GameStatus::Backlog => IconName::Layers,
        GameStatus::Wishlist => IconName::Gift,
        GameStatus::Paused => IconName::Pause,
        GameStatus::Dropped => IconName::Ban,
    }
}

fn tools(game: &Game) -> impl IntoElement + use<> {
    let id = game.id;
    let (edit, artwork, metadata) = (game.data.clone(), game.data.clone(), game.clone());
    let title = game.data.title.clone();
    v_flex()
        .gap_2()
        .child(
            Button::new("edit")
                .w_full()
                .icon(IconName::Pencil)
                .label("Editar")
                .on_click(move |_, window, cx| GameForm::open_edit(id, edit.clone(), window, cx)),
        )
        .child(
            Button::new("artwork")
                .w_full()
                .icon(IconName::Image)
                .label("Trocar imagens")
                .on_click(move |_, window, cx| {
                    ArtworkPicker::open(id, artwork.clone(), window, cx);
                }),
        )
        .child(
            Button::new("metadata")
                .w_full()
                .icon(IconName::Database)
                .label("Buscar informações")
                .on_click(move |_, window, cx| open_metadata_search(metadata.clone(), window, cx)),
        )
        .child(
            Button::new("delete")
                .ghost()
                .w_full()
                .icon(IconName::Trash)
                .label("Remover do catálogo")
                .on_click(move |_, window, cx| {
                    let finished = AppState::get(cx).finished_of(id).count();
                    let description = if finished == 0 {
                        "O jogo sai do catálogo. Não dá para desfazer.".to_owned()
                    } else {
                        format!(
                            "O jogo sai do catálogo, junto com {}. Não dá para desfazer.",
                            format::count(finished, "registro de zerado", "registros de zerado")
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

fn facts(game: &Game) -> Div {
    let data = &game.data;
    let heading =
        |label: &'static str| div().text_sm().text_color(color(theme::MUTED)).child(label);
    let tags =
        |label: &'static str, values: Vec<Div>| {
            (!values.is_empty()).then(|| {
                v_flex().gap_2().child(heading(label)).child(
                    h_flex()
                        .flex_wrap()
                        .gap_1p5()
                        .children(values.into_iter().map(|value| {
                            value
                                .px_2()
                                .py_1()
                                .border_1()
                                .border_color(color(theme::BORDER))
                                .text_color(color(theme::TEXT))
                        })),
                )
            })
        };
    let pages = [
        data.steam_app_id
            .map(|id| ("Steam", format!("https://store.steampowered.com/app/{id}"))),
        data.vndb_id
            .as_ref()
            .map(|id| ("VNDB", format!("https://vndb.org/{id}"))),
    ];
    let pages: Vec<_> = pages.into_iter().flatten().collect();
    v_flex()
        .gap_5()
        .children(tags(
            "Plataforma",
            data.platform.clone().map(system_tag).into_iter().collect(),
        ))
        .children(tags(
            "Começou em",
            data.started_on
                .map(format::date)
                .map(tag)
                .into_iter()
                .collect(),
        ))
        .children(tags(
            "Gêneros",
            data.genres.iter().cloned().map(tag).collect(),
        ))
        .children((!pages.is_empty()).then(|| {
            v_flex()
                .items_start()
                .gap_2()
                .child(heading("Ver em"))
                .child(
                    h_flex()
                        .gap_2()
                        .children(pages.into_iter().map(|(label, url)| {
                            Button::new(label)
                                .icon(IconName::ExternalLink)
                                .label(label)
                                .on_click(move |_, _, cx| cx.open_url(&url))
                        })),
                )
                .into_any_element()
        }))
}

/// What Steam charges now, with the usual price when it is on sale.
fn price_placeholder() -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(color(theme::MUTED))
                .child("Preço na Steam"),
        )
        .child(placeholder().w(px(110.)).h(px(24.)))
}

fn steam_price(price: StorePrice) -> impl IntoElement {
    let on_sale = price.discount_percent > 0;
    v_flex()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(color(theme::MUTED))
                .child("Preço na Steam"),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child(price.current_formatted),
                )
                .when(on_sale, |this| {
                    this.child(discount_badge(price.discount_percent))
                }),
        )
        .when(on_sale, |this| {
            this.child(
                div()
                    .text_xs()
                    .text_color(color(theme::MUTED))
                    .line_through()
                    .child(price.initial_formatted),
            )
        })
}

fn steam_reviews(reviews: Reviews) -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_sm()
                .text_color(color(theme::MUTED))
                .child("Avaliações na Steam"),
        )
        .child(wish_dialog::reviews(reviews))
}

/// What players report, with where it comes from and a way to ask again.
fn time_to_beat(game: &Game, lookup: Option<Lookup>) -> impl IntoElement + use<> {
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
    crate::widgets::open_dialog(window, cx, move |dialog, _, _| {
        dialog
            .title("Buscar informações")
            .w(px(860.))
            .centered()
            // Enter searches, so it must not close the dialog as it does by default.
            .on_ok(|_, _, _| false)
            .child(div().h(px(540.)).child(panel.clone()))
    });
}

fn playthroughs(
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
                .rounded(px(4.))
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
                        api.delete_finished(id).await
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

fn activity(game_id: i64, games: Vec<PlatformGame>, cx: &mut App) -> impl IntoElement + use<> {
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

/// Widest a text gets, so lines stay easy to read.
const TEXT_MAX_WIDTH: Pixels = px(760.);
/// Lines of a long text shown before "Ler mais".
const TEXT_LINES: usize = 6;

/// The summary. One in English can be read in Portuguese: it is translated only when the user asks,
/// and once translated it opens in Portuguese.
fn about_section(
    id: i64,
    summary: Option<&String>,
    column_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let original = summary.map(|text| text.trim().to_owned());
    let state = AppState::get(cx);
    let offered = state.integrations.deepl
        && original
            .as_deref()
            .is_some_and(|text| !text.is_empty() && format::looks_english(text));
    let Some(original) = original.filter(|_| offered) else {
        return text_section(
            id,
            "Sobre",
            summary,
            Around::default(),
            column_width,
            window,
            cx,
        );
    };
    let translated = state.translations.get(&original).cloned();
    let ready = match &translated {
        Some(Translated::Ready(text)) => Some(text.clone()),
        _ => None,
    };
    // Lives while the page is shown. Without a choice, a text translated before is in Portuguese.
    let chosen =
        window.use_keyed_state(SharedString::from(format!("language-{id}")), cx, |_, _| {
            None::<bool>
        });
    let portuguese = chosen.read(cx).unwrap_or(ready.is_some());
    let language = |id: &'static str, label: &'static str, to_portuguese: bool| {
        let chosen = chosen.clone();
        let original = original.clone();
        choice(id, label, portuguese == to_portuguese).on_click(move |_, _, cx| {
            chosen.update(cx, |chosen, cx| {
                *chosen = Some(to_portuguese);
                cx.notify();
            });
            if to_portuguese {
                AppState::global(cx).update(cx, |state, cx| state.translate(&original, cx));
            }
        })
    };
    let switch = choices([
        language("about-english", "Inglês", false),
        language("about-portuguese", "Português", true),
    ]);
    let note = |text: SharedString| {
        div()
            .text_xs()
            .text_color(color(theme::MUTED))
            .child(text)
            .into_any_element()
    };
    let note = match (portuguese, translated) {
        (false, _) => None,
        (true, Some(Translated::Ready(_))) => {
            Some(note("Traduzido automaticamente pelo DeepL".into()))
        }
        (true, Some(Translated::Failed(error))) => {
            Some(note(format!("Não foi possível traduzir: {error}").into()))
        }
        (true, _) => Some(note("Traduzindo…".into())),
    };
    let shown = match (portuguese, ready) {
        (true, Some(text)) => text,
        _ => original,
    };
    text_section(
        id,
        "Sobre",
        Some(&shown),
        Around {
            aside: Some(switch.into_any_element()),
            note,
        },
        column_width,
        window,
        cx,
    )
}

/// What a text section shows besides its text.
#[derive(Default)]
struct Around {
    /// Beside the title.
    aside: Option<AnyElement>,
    /// Under the text.
    note: Option<AnyElement>,
}

fn text_section(
    id: i64,
    title: &'static str,
    text: Option<&String>,
    around: Around,
    column_width: Pixels,
    window: &mut Window,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    let text = text.filter(|text| !text.trim().is_empty())?.clone();
    let long = line_count(&text, column_width.min(TEXT_MAX_WIDTH), window, cx) > TEXT_LINES;
    // Lives while the page is shown, so a text opens collapsed each time the game is opened.
    let open = window.use_keyed_state(
        SharedString::from(format!("text-{id}-{title}")),
        cx,
        |_, _| false,
    );
    let is_open = *open.read(cx);
    Some(
        v_flex()
            .gap_2()
            .max_w(TEXT_MAX_WIDTH)
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(section_title(title))
                    .children(around.aside),
            )
            .child(
                div()
                    .line_height(relative(1.6))
                    .when(long && !is_open, |this| this.line_clamp(TEXT_LINES))
                    .child(text),
            )
            .children(around.note)
            .when(long, |this| {
                this.child(
                    div().child(
                        Button::new(SharedString::from(format!("read-more-{title}")))
                            .ghost()
                            .small()
                            .label(if is_open { "Ler menos" } else { "Ler mais" })
                            .on_click(move |_, _, cx| {
                                open.update(cx, |open, cx| {
                                    *open = !*open;
                                    cx.notify();
                                });
                            }),
                    ),
                )
            }),
    )
}

/// How many lines a text takes at a width, wrapped as it will be painted in the body font. A
/// guess from the number of characters offered "Ler mais" on texts that were already whole.
fn line_count(text: &str, width: Pixels, window: &Window, cx: &App) -> usize {
    let theme = Theme::global(cx);
    let run = TextRun {
        len: text.len(),
        font: font(theme.font_family.clone()),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let shaped = window.text_system().shape_text(
        SharedString::from(text.to_owned()),
        theme.font_size,
        &[run],
        Some(width),
        None,
    );
    match shaped {
        Ok(lines) => lines
            .iter()
            .map(|line| line.wrap_boundaries().len() + 1)
            .sum(),
        // Without a layout, offering to open the text costs less than hiding part of it.
        Err(_) => usize::MAX,
    }
}

/// Space between achievements in the grid.
const ACHIEVEMENT_GAP: Pixels = px(8.);
/// The largest an achievement gets. Below it they grow to fill the row.
const ACHIEVEMENT_MAX: Pixels = px(72.);
/// Rows of achievements shown before the user asks for more.
const ACHIEVEMENT_ROWS: usize = 2;

/// Width of the column with the description, notes and achievements. The page lays its columns
/// out from its own width, so this follows from it.
fn text_column_width(page_width: Pixels, is_wide: bool) -> Pixels {
    let facts = if is_wide { px(210. + 40.) } else { px(0.) };
    // Page padding, cover column and its gap, and the facts column.
    page_width - PAGE_PADDING * 2. - SIDE_WIDTH - px(32.) - facts
}

/// Columns of the achievement grid and the side of each achievement: as few columns as keep each achievement at most `ACHIEVEMENT_MAX`,
/// so they fill the row without growing without end. The page lays its columns out from
/// its own width, so the width of the grid follows from it.
fn achievement_columns(text_width: Pixels) -> (usize, Pixels) {
    // The panel takes its padding and border.
    let grid = text_width - px(42.);
    let columns = ((grid + ACHIEVEMENT_GAP) / (ACHIEVEMENT_MAX + ACHIEVEMENT_GAP))
        .ceil()
        .max(1.);
    let size = ((grid + ACHIEVEMENT_GAP) / columns - ACHIEVEMENT_GAP).floor();
    (columns as usize, size)
}

/// Columns of equal width that take the whole row.
fn achievement_grid(columns: usize) -> Div {
    div().grid().grid_cols(columns as u16).gap(ACHIEVEMENT_GAP)
}

/// The first screenshots, each opening the viewer. Nothing when no store has any: there is nothing
/// the user could do about it here.
fn screenshots(
    id: i64,
    entry: Presentation,
    text_width: Pixels,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    const COLUMNS: usize = 3;
    const ROWS: usize = 2;
    const SPACE: Pixels = px(10.);
    let first = COLUMNS * ROWS;
    let width = ((text_width - SPACE * (COLUMNS - 1) as f32) / COLUMNS as f32).floor();
    let height = (width * 9. / 16.).floor();
    let grid = || h_flex().flex_wrap().gap(SPACE);
    let (count, body) = match entry {
        Presentation::Failed(_) => return None,
        Presentation::Pending => (
            0,
            grid().children((0..COLUMNS).map(|_| placeholder().w(width).h(height))),
        ),
        Presentation::Ready(showcase) => {
            let (shots, _) = gallery::shown(&showcase.screenshots, cx);
            if shots.is_empty() {
                return None;
            }
            let thumbs: Vec<_> = shots
                .iter()
                .take(first)
                .enumerate()
                .map(|(index, shot)| {
                    gallery::thumb(("screenshot", index), shot, width, height, cx)
                        .hover(|this| this.opacity(0.85))
                        .on_click(move |_, window, cx| {
                            open_viewer("Screenshots", Subject::Game(id), index, window, cx);
                        })
                })
                .collect();
            (shots.len(), grid().children(thumbs))
        }
    };
    Some(
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(section_title("Screenshots"))
                    .when(count > first, |this| {
                        this.child(
                            Button::new("all-screenshots")
                                .ghost()
                                .small()
                                .label(format!("Ver todas ({count})"))
                                .on_click(move |_, window, cx| {
                                    open_viewer("Screenshots", Subject::Game(id), 0, window, cx);
                                }),
                        )
                    }),
            )
            .child(body),
    )
}

/// Steam achievements and PlayStation trophies of the accounts linked to the game.
fn achievements_section(
    id: i64,
    entry: Achievements,
    (columns, size): (usize, Pixels),
    cx: &mut App,
) -> impl IntoElement + use<> {
    let pending = matches!(entry, Achievements::Pending);
    let note = |text: &'static str| div().text_color(color(theme::MUTED)).child(text);
    let body = match entry {
        // The shape of what is coming, so the page does not jump when it arrives.
        Achievements::Pending => {
            panel()
                .gap_3()
                .child(
                    h_flex()
                        .gap_3()
                        .child(placeholder().w(px(70.)).h(px(22.)))
                        .child(placeholder().w(px(180.)))
                        .child(div().flex_1())
                        .child(placeholder().w(px(120.))),
                )
                .child(placeholder().h(px(6.)).rounded_full())
                .child(achievement_grid(columns).children(
                    (0..columns * ACHIEVEMENT_ROWS).map(|_| placeholder().w_full().h(size)),
                ))
                .into_any_element()
        }
        Achievements::Failed(error) => div()
            .id("achievements-error")
            .child(note("Não foi possível ler as conquistas."))
            .tooltip(move |window, cx| Tooltip::new(error.clone()).build(window, cx))
            .into_any_element(),
        Achievements::Ready { report, expanded } => {
            let empty = report.sets.is_empty() && report.errors.is_empty();
            let sets: Vec<_> = report
                .sets
                .into_iter()
                .enumerate()
                .map(|(index, set)| achievement_set(id, index, set, expanded, (columns, size), cx))
                .collect();
            v_flex()
                .gap_4()
                .when(empty, |this| {
                    this.child(note("Os jogos vinculados não têm conquistas."))
                })
                .children(report.errors.into_iter().map(|error| {
                    div()
                        .text_sm()
                        .text_color(color(theme::DANGER))
                        .child(error)
                }))
                .children(sets)
                .into_any_element()
        }
    };
    v_flex()
        .gap_3()
        .child(
            h_flex()
                .justify_between()
                .child(section_title("Conquistas"))
                .child(
                    refresh_button(
                        Button::new("achievements-refresh").small(),
                        pending,
                        ICON_BUTTON,
                    )
                    .tooltip("Ler de novo")
                    .on_click(move |_, _, cx| {
                        AppState::global(cx)
                            .update(cx, |state, cx| state.load_achievements(id, true, cx));
                    }),
                ),
        )
        .child(body)
}

fn achievement_set(
    id: i64,
    index: usize,
    set: AchievementSet,
    expanded: bool,
    (columns, size): (usize, Pixels),
    cx: &mut App,
) -> impl IntoElement + use<> {
    let total = set.achievements.len();
    let first = columns * ACHIEVEMENT_ROWS;
    let unlocked = set.achievements.iter().filter(|a| a.unlocked).count();
    let share = unlocked as f32 / total.max(1) as f32;
    let platinum = set
        .achievements
        .iter()
        .any(|a| a.unlocked && a.grade == Some(TrophyGrade::Platinum));
    let mut achievements = set.achievements;
    // What was unlocked last comes first, then what most players have, which is next in reach.
    achievements.sort_by(|a, b| {
        b.unlocked.cmp(&a.unlocked).then_with(|| {
            if a.unlocked {
                b.unlocked_at.cmp(&a.unlocked_at)
            } else {
                b.rarity.unwrap_or(0.).total_cmp(&a.rarity.unwrap_or(0.))
            }
        })
    });
    let overflow = total.saturating_sub(first);
    let tiles: Vec<_> = achievements
        .into_iter()
        .take(if expanded { total } else { first })
        .enumerate()
        .map(|(n, achievement)| achievement_tile(index, n, achievement, size, cx))
        .collect();
    let what = if set.platform == Platform::Playstation {
        "troféus"
    } else {
        "conquistas"
    };
    panel()
        .gap_3()
        .child(
            h_flex()
                .gap_3()
                .child(tag(format::platform(set.platform)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(set.name),
                )
                .when(platinum, |this| {
                    this.child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::PLATINUM))
                            .child("Platinado"),
                    )
                })
                .child(
                    div()
                        .text_sm()
                        .text_color(color(theme::MUTED))
                        .child(format!(
                            "{unlocked} de {total} {what} · {}%",
                            (share * 100.).round()
                        )),
                ),
        )
        .child(
            div()
                .h(px(6.))
                .w_full()
                .rounded_full()
                .bg(color(theme::BORDER))
                .child(
                    div()
                        .h_full()
                        .w(relative(share))
                        .rounded_full()
                        .bg(color(theme::ACCENT)),
                ),
        )
        .child(achievement_grid(columns).children(tiles))
        .when(overflow > 0, |this| {
            this.child(
                Button::new(("achievements-more", index))
                    .ghost()
                    .label(if expanded {
                        "Mostrar menos".to_owned()
                    } else {
                        format!("Mostrar mais ({overflow})")
                    })
                    .on_click(move |_, _, cx| {
                        AppState::global(cx)
                            .update(cx, |state, cx| state.toggle_achievements(id, cx));
                    }),
            )
        })
}

/// An achievement as its icon alone. The name, description and date show on hover.
fn achievement_tile(
    set: usize,
    n: usize,
    achievement: Achievement,
    size: Pixels,
    cx: &mut App,
) -> impl IntoElement + use<> {
    // A locked secret keeps its secret, as on the console and in the Steam client.
    let secret = achievement.hidden && !achievement.unlocked;
    // The icon fills its cell, whatever size the grid gives it.
    let picture = achievement
        .icon_url
        .as_deref()
        .filter(|_| !secret)
        .map(|url| images::picture(url, ImageSize::Thumb, cx));
    let icon = match picture {
        Some(Picture::Ready(image)) => img(image)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        Some(Picture::Loading) => placeholder().size_full().rounded_none().into_any_element(),
        Some(Picture::Missing) | None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(color(theme::MUTED))
            .child(Icon::new(if secret {
                IconName::Lock
            } else {
                IconName::Trophy
            }))
            .into_any_element(),
    };
    let grade = achievement.grade.map(|grade| match grade {
        TrophyGrade::Bronze => theme::BRONZE,
        TrophyGrade::Silver => theme::SILVER,
        TrophyGrade::Gold => theme::GOLD,
        TrophyGrade::Platinum => theme::PLATINUM,
    });
    let name: SharedString = if secret {
        "Conquista secreta".into()
    } else {
        achievement.name.clone().into()
    };
    let description: Option<SharedString> = achievement
        .description
        .clone()
        .filter(|_| !secret)
        .map(Into::into);
    let detail: SharedString = match (achievement.unlocked, achievement.unlocked_at) {
        (true, Some(at)) => format!("Desbloqueada em {}", format::date(at.date_naive())),
        (true, None) => "Desbloqueada".to_owned(),
        (false, _) => match achievement.rarity {
            Some(rarity) => format!("Bloqueada · {rarity:.1}% dos jogadores têm").replace('.', ","),
            None => "Bloqueada".to_owned(),
        },
    }
    .into();
    let unlocked = achievement.unlocked;
    div()
        .id(SharedString::from(format!("achievement-{set}-{n}")))
        .relative()
        .w_full()
        // The grid sets the width; the height follows the same sum, so the cell stays square.
        .h(size)
        .rounded_md()
        .bg(color(theme::RAISED))
        .overflow_hidden()
        .when(!unlocked, |this| this.opacity(0.3))
        .child(icon)
        // The trophy grade as a strip along the bottom, the way PSN tints its trophies.
        .children(grade.map(|tint| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .w_full()
                .h(px(3.))
                .bg(color(tint))
        }))
        .tooltip(move |window, cx| {
            let (name, description, detail) = (name.clone(), description.clone(), detail.clone());
            Tooltip::element(move |_, _| {
                v_flex()
                    .max_w(px(280.))
                    .gap_1()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(color(theme::STRONG))
                            .child(name.clone()),
                    )
                    .children(
                        description.clone().map(|text| {
                            div().text_sm().text_color(color(theme::MUTED)).child(text)
                        }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(color(if unlocked {
                                theme::ACCENT
                            } else {
                                theme::MUTED
                            }))
                            .child(detail.clone()),
                    )
            })
            .build(window, cx)
        })
}

/// Width of a cover among the similar games.
const SIMILAR_COVER: Pixels = px(112.);

/// Other games of the catalogue like this one. Nothing while they are read or when IGDB cannot say:
/// the page is complete without them.
fn similar_section(games: Vec<(Game, Kinship)>, cx: &mut App) -> Option<impl IntoElement + use<>> {
    if games.is_empty() {
        return None;
    }
    let cards: Vec<_> = games
        .into_iter()
        .map(|(game, kinship)| {
            let id = game.id;
            v_flex()
                .id(("similar", id as u64))
                .group("similar")
                .flex_none()
                .w(SIMILAR_COVER)
                .gap_1p5()
                .cursor_pointer()
                .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
                .child(cover(&game.data, SIMILAR_COVER, cx))
                .child(
                    v_flex()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .group_hover("similar", |this| {
                                    this.text_color(color(theme::ACCENT))
                                })
                                .truncate()
                                .child(game.data.title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(theme::MUTED))
                                .child(format::kinship(kinship)),
                        ),
                )
        })
        .collect();
    Some(
        v_flex()
            .gap_3()
            .child(section_title("Parecidos que você já tem"))
            .child(h_flex().flex_wrap().items_start().gap_4().children(cards)),
    )
}
