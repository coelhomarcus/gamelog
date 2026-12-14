//! The page of a game an account owns that is not in the diary. Laid out as the page of any game,
//! with what the account and its store say about it: start or install it, and bring it into the
//! diary, on whichever shelf.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AddPlatformGame, GameInput, GameStatus, Platform, PlatformGame, Showcase};

use super::{
    OVERLAP, SIDE_WIDTH, WIDE_PAGE,
    about::{about_section, screenshots, text_column_width},
    heading, hero, status_icon, steam_reviews,
};
use crate::{
    api::Subject,
    format,
    shell::page_width,
    state::{
        AppState, Presentation, add_to_catalogue, install_on_steam, play_on_steam, set_hidden,
    },
    theme::{self, TypeScale as _, color},
    views::{
        download_dialog::Offer, finished_form::FinishedForm, friends, link::LinkDialog,
        tiles::PAGE_PADDING,
    },
    widgets::{cover, panel, play_button, tag},
};

/// The shelves a game can go straight to. "Desejado" is for what the user does not have.
const SHELVES: [GameStatus; 4] = [
    GameStatus::Playing,
    GameStatus::Backlog,
    GameStatus::Paused,
    GameStatus::Dropped,
];

pub fn render(game: &PlatformGame, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = AppState::get(cx);
    let subject = Subject::Account(game.platform, game.external_id.clone());
    let presentation = state.presentations.get(&subject).cloned();
    let showcase = match &presentation {
        Some(Presentation::Ready(showcase)) => Some(showcase.clone()),
        _ => None,
    };
    let data = data_of(game, showcase.as_ref());
    let key = format!("{:?}-{}", game.platform, game.external_id);
    let page_width = page_width(window);
    let is_wide = page_width >= WIDE_PAGE;
    let text_width = text_column_width(page_width, is_wide);

    let text = v_flex()
        .flex_1()
        .min_w_0()
        .gap_8()
        .children(about_section(
            &key,
            data.summary.as_ref(),
            text_width,
            window,
            cx,
        ))
        .children(presentation.and_then(|entry| screenshots(subject, entry, text_width, cx)));
    let facts = facts(showcase.as_ref()).children(friends::owners(steam_app(game), cx));

    v_flex()
        .size_full()
        .overflow_y_scrollbar()
        .id(SharedString::from(format!("account-page-{key}")))
        .child(hero(&data, window, cx))
        .child(
            h_flex()
                .flex_none()
                .items_start()
                .gap_8()
                .px(PAGE_PADDING)
                .pb_10()
                .mt(-OVERLAP)
                .child(side(game, &data, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_6()
                        .child(heading(&data))
                        .child(strip(game))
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

/// What the page shows of the game, as if it were in the catalogue.
fn data_of(game: &PlatformGame, showcase: Option<&Showcase>) -> GameInput {
    GameInput {
        title: game.name.clone(),
        cover_url: game.cover().map(str::to_owned),
        cover_explicit: game.image_explicit,
        hero_url: showcase.and_then(|showcase| {
            (showcase.hero_url.clone()).or_else(|| Some(showcase.screenshots.first()?.url.clone()))
        }),
        summary: showcase.and_then(|showcase| showcase.summary.clone()),
        release_date: showcase.and_then(|showcase| showcase.release_date),
        developer: showcase.and_then(|showcase| showcase.developers.first().cloned()),
        ..GameInput::default()
    }
}

fn steam_app(game: &PlatformGame) -> Option<i64> {
    (game.platform == Platform::Steam)
        .then(|| game.external_id.parse().ok())
        .flatten()
}

/// What the account knows: where it is, when it was last played and for how long.
fn strip(game: &PlatformGame) -> impl IntoElement + use<> {
    let mut cells = vec![("Conta", format::platform(game.platform).to_owned())];
    if game.shared {
        cells.push(("Origem", "Família Steam".to_owned()));
    }
    if let Some(at) = game.last_played_at {
        cells.push(("Última vez", format::date(at.date_naive())));
    }
    if game.playtime_minutes > 0 {
        cells.push(("Tempo de jogo", format::minutes(game.playtime_minutes)));
    }
    cells.push(("No Diário", "Ainda não".to_owned()));
    h_flex()
        .flex_wrap()
        .items_start()
        .gap_x_8()
        .gap_y_3()
        .px_4()
        .py_3()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
        .children(cells.into_iter().map(|(label, value)| {
            v_flex()
                .flex_none()
                .gap_1()
                .child(div().text_xs().text_color(color(theme::MUTED)).child(label))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(value),
                )
        }))
}

/// The cover, how to play it here and the ways into the diary.
fn side(game: &PlatformGame, data: &GameInput, cx: &mut App) -> impl IntoElement + use<> {
    let image = cover(data, SIDE_WIDTH, cx).shadow_lg();
    let request = |status: Option<GameStatus>| AddPlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        game_id: None,
        status,
    };
    let add = request(None);
    let shelves = h_flex()
        .justify_between()
        .children(SHELVES.into_iter().map(|status| {
            let request = request(Some(status));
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
                .hover(|this| this.bg(color(theme::RAISED)).text_color(tint))
                .tooltip(move |window, cx| {
                    let hint = format!("Adicionar ao Diário em {}", format::status(status));
                    Tooltip::new(hint).build(window, cx)
                })
                .on_click(move |_, window, cx| add_to_catalogue(request.clone(), window, cx))
                .child(Icon::new(status_icon(status)).size_5())
                .child(
                    div()
                        .text_step(theme::MICRO)
                        .whitespace_nowrap()
                        .child(format::status(status)),
                )
        }));
    let (finished, link, hide) = (game.clone(), game.clone(), game.clone());
    let store_page = match game.platform {
        Platform::Steam => Some((
            "Abrir na Steam",
            format!("https://store.steampowered.com/app/{}", game.external_id),
        )),
        Platform::Vndb => Some((
            "Abrir no VNDB",
            format!("https://vndb.org/{}", game.external_id),
        )),
        Platform::Playstation | Platform::Jast => None,
    };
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
                    Button::new("add-to-diary")
                        .primary()
                        .w_full()
                        .icon(IconName::Plus)
                        .label("Adicionar ao Diário")
                        .tooltip("Sem situação: escolha uma prateleira abaixo para pôr nela")
                        .on_click(move |_, window, cx| add_to_catalogue(add.clone(), window, cx)),
                )
                .child(shelves)
                .child(div().h(theme::HAIRLINE).bg(color(theme::BORDER)))
                .child(
                    Button::new("finished")
                        .ghost()
                        .w_full()
                        .icon(IconName::Trophy)
                        .label("Registrar zerado")
                        .on_click(move |_, window, cx| {
                            FinishedForm::open_from_account(&finished, window, cx);
                        }),
                ),
        )
        .child(
            v_flex()
                .gap_2()
                .child(
                    Button::new("link")
                        .w_full()
                        .icon(IconName::Link)
                        .label("Já está no Diário")
                        .tooltip("Ligar a um jogo do Diário com outro nome")
                        .on_click(move |_, window, cx| LinkDialog::open(link.clone(), window, cx)),
                )
                .children(store_page.map(|(label, url)| {
                    Button::new("store-page")
                        .w_full()
                        .icon(IconName::ExternalLink)
                        .label(label)
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }))
                .child(
                    Button::new("hide")
                        .ghost()
                        .w_full()
                        .icon(IconName::EyeOff)
                        .label("Ocultar da conta")
                        .on_click(move |_, window, cx| set_hidden(&hide, true, window, cx)),
                ),
        )
}

/// "Jogar" when this computer has it, or how to bring it here: through Steam or from JAST Store.
fn launch(game: &PlatformGame, cx: &App) -> Option<AnyElement> {
    let state = AppState::get(cx);
    if let Some(offer) = Offer::of(game, state) {
        let store = game.clone();
        let button = Button::new("download")
            .w_full()
            .icon(offer.icon())
            .label(offer.label())
            .on_click(move |_, window, cx| offer.act(&store, window, cx));
        return Some(button.into_any_element());
    }
    let app_id = steam_app(game)?;
    let name = game.name.clone();
    if let Some(installed) = state.installed.get(&app_id) {
        let details = format!("Instalado · {}", format::bytes(installed.size));
        return Some(
            v_flex()
                .gap_1p5()
                .child(
                    play_button("play", move |window, cx| {
                        play_on_steam(app_id, &name, window, cx);
                    })
                    .w_full(),
                )
                .child(
                    div()
                        .text_xs()
                        .text_center()
                        .text_color(color(theme::MUTED))
                        .child(details),
                )
                .into_any_element(),
        );
    }
    let install = Button::new("install")
        .w_full()
        .icon(IconName::Download)
        .label("Instalar na Steam")
        .on_click(move |_, window, cx| install_on_steam(app_id, &name, window, cx));
    Some(install.into_any_element())
}

/// What the store says of it, beside the text.
fn facts(showcase: Option<&Showcase>) -> Div {
    let heading =
        |label: &'static str| div().text_sm().text_color(color(theme::MUTED)).child(label);
    let group = |label: &'static str, values: Vec<String>| {
        (!values.is_empty()).then(|| {
            v_flex().gap_2().child(heading(label)).child(
                h_flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(values.into_iter().map(tag)),
            )
        })
    };
    let Some(showcase) = showcase else {
        return v_flex();
    };
    v_flex()
        .gap_6()
        .children(showcase.reviews.clone().map(steam_reviews))
        .children(group("Desenvolvedora", showcase.developers.clone()))
        .children(group("Distribuidora", showcase.publishers.clone()))
        .children(group("Marcadores", showcase.tags.clone()))
}
