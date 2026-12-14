//! Everything about one game.

use std::path::Path;

use gamelog_shared::{FinishedEntry, Game, GameStatus, PlatformGame, Reviews, StorePrice};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    api::Subject,
    edit::Edit,
    format,
    launcher::Start,
    shell::page_width,
    state::{AppState, Presentation, change, install_on_steam, play},
    theme::{self, TypeScale as _, color},
    views::{
        artwork_picker::ArtworkPicker,
        download_dialog::{DownloadDialog, Offer},
        finished_form::FinishedForm,
        friends,
        game_form::GameForm,
        game_form::text_input,
        launch_dialog::LaunchDialog,
        library::show_genre,
        search_panel::SearchPanel,
        tiles::PAGE_PADDING,
        wish_dialog,
    },
    widgets::{
        Backdrop, aspect_ratio, backdrop, confirm_removal, cover, dialog_body_height,
        discount_badge, empty_state, no_art, panel, placeholder, play_button, stars, system_tag,
        tag,
    },
};

mod about;
mod achievements;
mod playthroughs;
mod sessions;
mod time_to_beat;

use self::{
    about::{Around, about_section, screenshots, text_column_width, text_section},
    achievements::{achievement_columns, achievements_section},
    playthroughs::{activity, playthroughs},
    sessions::sessions,
    time_to_beat::time_to_beat,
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
        .child(playthroughs(&game, finished.clone(), &accounts))
        .children(sessions(id, cx))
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
        // Last: the pictures are to look at once the rest is read.
        .children(presentation.and_then(|entry| screenshots(id, entry, text_width, cx)));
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
                .text_step(theme::DISPLAY)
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
        .children(launch(game, cx))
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
                .child(div().h(theme::HAIRLINE).bg(color(theme::BORDER)))
                .child(status_picker(game)),
        )
        .child(tools(game))
}

/// "Jogar" when this computer can start the game. When it cannot, how to bring it here: from JAST
/// Store, or through Steam.
fn launch(game: &Game, cx: &App) -> Option<AnyElement> {
    let state = AppState::get(cx);
    let name = game.data.title.clone();
    let id = game.id;
    if let Some(start) = state.start_of(id) {
        let details = match start {
            Start::Steam(installed) => {
                let mut details = vec![format!("Instalado · {}", format::bytes(installed.size))];
                if installed.is_pending {
                    details.push("a Steam atualiza antes de abrir".to_owned());
                }
                details
            }
            // What opens it is set in "Como abrir", and needs no reminder here.
            Start::Program(_) | Start::Emulated { .. } => vec![],
        };
        let play = play_button("play", move |window, cx| play(id, window, cx)).w_full();
        let details = (!details.is_empty()).then(|| {
            div()
                .text_xs()
                .text_center()
                .text_color(color(theme::MUTED))
                .child(details.join(" · "))
        });
        return Some(
            v_flex()
                .gap_1p5()
                .child(play)
                .children(details)
                // The patches and extras come apart from the game.
                .children(state.jast_game_of(id).cloned().map(|store| {
                    Button::new("store-files")
                        .ghost()
                        .w_full()
                        .icon(IconName::Download)
                        .label("Arquivos da JAST Store")
                        .on_click(move |_, window, cx| {
                            DownloadDialog::open(store.clone(), window, cx);
                        })
                }))
                .into_any_element(),
        );
    }
    if state.launch_path(id).is_some() {
        let system = game.data.platform.clone().unwrap_or_default();
        return Some(
            div()
                .text_xs()
                .text_center()
                .text_color(color(theme::GOLD))
                .child(format!(
                    "Para jogar, defina em Configurações o emulador de {system}."
                ))
                .into_any_element(),
        );
    }
    if let Some(store) = state.jast_game_of(id).cloned()
        && let Some(offer) = Offer::of(&store, state)
    {
        let button = Button::new("download")
            .w_full()
            .icon(offer.icon())
            .label(offer.label())
            .on_click(move |_, window, cx| offer.act(&store, window, cx));
        return Some(button.into_any_element());
    }
    let app_id = state
        .steam_app_of(game.id)
        .filter(|id| state.can_install(*id))?;
    let install = Button::new("install")
        .w_full()
        .icon(IconName::Download)
        .label("Instalar na Steam")
        .on_click(move |_, window, cx| install_on_steam(app_id, &name, window, cx));
    Some(install.into_any_element())
}

/// "Okami.iso", for a path.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// "pcsx2-qt", for the program of an emulator.
pub fn program_name(path: &Path) -> String {
    path.file_stem().map_or_else(
        || file_name(path),
        |name| name.to_string_lossy().into_owned(),
    )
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
                .rounded(theme::RADIUS)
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
                        .text_step(theme::MICRO)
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
            Button::new("launch-settings")
                .w_full()
                .icon(IconName::Settings)
                .label("Como abrir")
                .tooltip("Programa, emulador, inicialização e atalho na área de trabalho")
                .on_click(move |_, window, cx| LaunchDialog::open(id, window, cx)),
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
                                api.delete_game(id).await.map(|()| Edit::GameRemoved(id))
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
    let framed = |value: Div| {
        value
            .px_2()
            .py_1()
            .border_1()
            .border_color(color(theme::BORDER))
            .text_color(color(theme::TEXT))
    };
    let tags = |label: &'static str, values: Vec<AnyElement>| {
        (!values.is_empty()).then(|| {
            v_flex()
                .gap_2()
                .child(heading(label))
                .child(h_flex().flex_wrap().gap_1p5().children(values))
        })
    };
    let plain = |value: Div| framed(value).into_any_element();
    // A genre leads to the other games of the catalogue that have it.
    let genres = data.genres.iter().enumerate().map(|(index, genre)| {
        let shown = SharedString::from(genre.clone());
        framed(tag(genre.clone()))
            .id(("genre", index))
            .cursor_pointer()
            .hover(|this| this.border_color(color(theme::PRIMARY)))
            .tooltip(|window, cx| Tooltip::new("Ver na biblioteca").build(window, cx))
            .on_click(move |_, _, cx| show_genre(shown.clone(), cx))
            .into_any_element()
    });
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
            data.platform
                .clone()
                .map(system_tag)
                .map(plain)
                .into_iter()
                .collect(),
        ))
        .children(tags(
            "Começou em",
            data.started_on
                .map(format::date)
                .map(tag)
                .map(plain)
                .into_iter()
                .collect(),
        ))
        .children(tags("Gêneros", genres.collect()))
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
    crate::widgets::open_dialog(window, cx, move |dialog, window, _| {
        let height = dialog_body_height(px(540.), false, window);
        dialog
            .title("Buscar informações")
            .w(theme::DIALOG_LG)
            .centered()
            // Enter searches, so it must not close the dialog as it does by default.
            .on_ok(|_, _, _| false)
            .child(div().h(height).child(panel.clone()))
    });
}
