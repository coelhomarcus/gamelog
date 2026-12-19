//! Identity and current play. Reuse catalogue covers and their visibility rules.
use super::{NOW, Stats, card, detail};
use crate::{
    format,
    hint::Hint as _,
    images::{self, Cache, ImageSize},
    motion, profile,
    state::{AppState, SettingsTab},
    theme::{self, TypeScale as _, color},
    widgets::{self, Button, Glassy as _, section_title},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};

const HEADER: Pixels = px(140.);
/// Of the games in play the card lists; the rest are a click away in the diary.
const PLAYING: usize = 3;

fn background(playing: &[i64], cx: &mut App) -> Div {
    let state = AppState::get(cx);
    let mut art = Vec::new();
    for game in playing
        .iter()
        .filter_map(|&id| state.game(id))
        .chain(&state.library.games)
    {
        if game.data.cover_explicit && !state.config.show_explicit_covers {
            continue;
        }
        if let Some(url) = &game.data.cover_url
            && !art.contains(url)
        {
            art.push(url.clone());
            if art.len() == 6 {
                break;
            }
        }
    }
    // GPUI clips descendants to a rectangle. Round each painted layer at the
    // inner edge of the glass, including the last cover when it fades in.
    let radius = theme::RADIUS_XL - theme::HAIRLINE;
    let shade = color(theme::BACKGROUND);
    let pictures = art
        .into_iter()
        .enumerate()
        .rev()
        .map(|(index, url)| {
            let image = Cache::Covers.load(&url, ImageSize::Cover, cx);
            div()
                .flex_1()
                .h_full()
                .min_w_0()
                .overflow_hidden()
                .children(image.map(|image| {
                    motion::draw(move |w, cx| {
                        let t = images::arrival(&image, cx);
                        if t < 1. {
                            w.request_animation_frame()
                        }
                        img(image)
                            .size_full()
                            .when(index == 0, |image| {
                                image.rounded_tr(radius).rounded_br(radius)
                            })
                            .object_fit(ObjectFit::Cover)
                            .opacity(t * 0.82)
                    })
                }))
        })
        .collect::<Vec<_>>();
    div()
        .absolute()
        .inset_0()
        .rounded(radius)
        .bg(widgets::tinted(theme::PRIMARY, theme::glow() * 0.48))
        .child(
            h_flex()
                .absolute()
                .right_0()
                .top_0()
                .h_full()
                .w(relative(0.68))
                .gap(px(2.))
                .children(pictures),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(linear_gradient(
                    90.,
                    linear_color_stop(shade, 0.35),
                    linear_color_stop(shade.opacity(0.12), 0.9),
                )),
        )
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(radius)
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(shade.opacity(0.08), 0.1),
                    linear_color_stop(shade.opacity(0.8), 1.),
                )),
        )
}

pub(super) fn header(me: &profile::Profile, stats: Option<&Stats>, cx: &mut App) -> Div {
    let state = AppState::get(cx);
    let shown = profile::shown(me, &state.profiles);
    let accounts = profile::accounts(me, &state.profiles)
        .iter()
        .map(|account| {
            div()
                .id(("profile-account", account.platform as usize))
                .child(widgets::platform_icon(account.platform).size(px(18.)))
                .hint(format!(
                    "{} · {}",
                    format::platform(account.platform),
                    account.name
                ))
        })
        .collect::<Vec<_>>();
    let total = state.library.finished.len();
    let picture = match shown.picture {
        profile::Shows::Initial => h_flex()
            .size_full()
            .justify_center()
            .rounded_full()
            .bg(widgets::accent())
            .text_step(theme::HEADING)
            .font_weight(FontWeight::BOLD)
            .child(shown.name.chars().next().unwrap_or('?').to_string())
            .into_any_element(),
        _ => widgets::profile_picture(&shown, cx),
    };
    let numbers = if let Some(stats) = stats {
        let count = |icon, n, one, many| {
            h_flex()
                .gap_1p5()
                .child(Icon::new(icon).size(px(15.)).text_color(color(theme::TEXT)))
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format::count(n, one, many)),
                )
        };
        h_flex()
            .gap_5()
            .child(count(IconName::Gamepad2, stats.collection, "jogo", "jogos"))
            .child(count(IconName::Trophy, total, "zerado", "zerados"))
            .child(count(
                IconName::Layers,
                stats.systems,
                "sistema",
                "sistemas",
            ))
    } else {
        h_flex().child(widgets::placeholder().w(px(220.)).h(px(20.)))
    };
    widgets::glass(h_flex())
        .relative()
        .flex_none()
        .h(HEADER)
        .rounded(theme::RADIUS_XL)
        .overflow_hidden()
        .child(background(stats.map_or(&[], |s| s.playing.as_slice()), cx))
        .child(
            h_flex()
                .relative()
                .w_full()
                .px_6()
                .gap_5()
                .child(
                    div()
                        .size(px(88.))
                        .flex_none()
                        .p_1()
                        .rounded_full()
                        .border_1()
                        .border_color(widgets::accent_outline())
                        .bg(color(theme::RAISED))
                        .child(picture),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .mr(px(140.))
                        .gap_1p5()
                        .child(
                            h_flex()
                                .gap_3()
                                .child(
                                    div()
                                        .truncate()
                                        .text_step(theme::HEADING)
                                        .text_color(color(theme::STRONG))
                                        .font_weight(FontWeight::BOLD)
                                        .child(shown.name),
                                )
                                .children(accounts),
                        )
                        .when(!me.bio.is_empty(), |el| {
                            el.child(
                                div()
                                    .max_w(px(500.))
                                    .line_clamp(2)
                                    .text_step(theme::BODY)
                                    .child(me.bio.clone()),
                            )
                        })
                        .child(numbers),
                )
                .child(
                    div()
                        .absolute()
                        .right_4()
                        .top_0()
                        .rounded(theme::RADIUS)
                        .bg(color(theme::BACKGROUND).opacity(0.8))
                        .child(
                            Button::new("edit")
                                .glassy()
                                .icon(IconName::Pencil)
                                .label("Editar perfil")
                                .on_click(|_, _, cx| {
                                    AppState::open_settings(SettingsTab::Profile, cx)
                                }),
                        ),
                ),
        )
}

pub(super) fn playing(stats: &Stats, width: Pixels, cx: &mut App) -> Div {
    let rows = stats
        .playing
        .iter()
        .take(PLAYING)
        .filter_map(|&id| {
            let game = AppState::get(cx).game(id)?.data.clone();
            let cover = widgets::cover(&game, px(30.), cx);
            let system = game.platform.map(|s| crate::systems::label(&s.into()));
            let since = game
                .started_on
                .map(|date| format!("Desde {}", format::date(date)));
            let subtitle = system
                .map(|s| s.to_string())
                .into_iter()
                .chain(since)
                .collect::<Vec<_>>()
                .join(" · ");
            Some(
                h_flex()
                    .id(("in-play", id as u64))
                    .gap_3()
                    .px_1()
                    .py_0p5()
                    .rounded(theme::RADIUS)
                    .cursor_pointer()
                    .hover(|s| s.bg(widgets::sheen()))
                    .child(cover)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(game.title),
                            )
                            .when(!subtitle.is_empty(), |el| {
                                el.child(detail(subtitle).truncate())
                            }),
                    )
                    .child(
                        Icon::new(IconName::ChevronRight)
                            .size(px(14.))
                            .text_color(color(theme::MUTED)),
                    )
                    .on_click(move |_, _, cx| AppState::open_game(id, cx)),
            )
        })
        .collect::<Vec<_>>();
    card(width, NOW)
        .child(
            h_flex()
                .gap_2()
                .h(theme::CONTROL_HEIGHT)
                .child(
                    Icon::new(IconName::Play)
                        .size(px(17.))
                        .text_color(color(theme::SUCCESS)),
                )
                .child(section_title("Jogando"))
                .child(detail(stats.playing.len().to_string()))
                .child(div().flex_1())
                .when(stats.playing.len() > PLAYING, |el| {
                    el.child(
                        Button::new("all-playing")
                            .glassy()
                            .label("Ver todos")
                            .on_click(|_, _, cx| crate::views::diary::show_playing(cx)),
                    )
                }),
        )
        .when(rows.is_empty(), |el| {
            el.child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Gamepad2)
                            .size(px(30.))
                            .text_color(color(theme::MUTED)),
                    )
                    .child(detail("Nenhum jogo em andamento.")),
            )
        })
        .child(v_flex().gap_0p5().children(rows))
}
