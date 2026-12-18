//! Identity, pinned games and current play. Reuse catalogue covers and their visibility rules.
use super::{Stats, detail, pinned, toggle};
use crate::{
    format,
    hint::Hint as _,
    images::{self, Cache, ImageSize},
    motion, profile,
    state::{AppState, SettingsTab},
    theme::{self, TypeScale as _, color},
    views::{game_form::text_input, link},
    widgets::{self, Button, Glassy as _, panel, section_title},
};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Game;

const HEIGHT: Pixels = px(254.);
const HEADER: Pixels = px(178.);

pub(super) fn pins(me: &profile::Profile, cx: &App) -> Vec<i64> {
    let state = AppState::get(cx);
    me.favorites
        .iter()
        .filter_map(|&(id, date)| {
            state
                .game(id)
                .filter(|g| g.created_at == date)
                .map(|g| g.id)
        })
        .collect()
}

fn background(pins: &[i64], playing: &[i64], cx: &mut App) -> Div {
    let state = AppState::get(cx);
    let mut art = Vec::new();
    for game in pins
        .iter()
        .chain(playing)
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

pub(super) fn header(
    me: &profile::Profile,
    pins: &[i64],
    stats: Option<&Stats>,
    cx: &mut App,
) -> Div {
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
            .text_step(theme::DISPLAY)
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
        .child(background(
            pins,
            stats.map_or(&[], |s| s.playing.as_slice()),
            cx,
        ))
        .child(
            h_flex()
                .relative()
                .w_full()
                .px_7()
                .gap_6()
                .child(
                    div()
                        .size(px(108.))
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
                        .gap_2()
                        .child(
                            h_flex()
                                .gap_3()
                                .child(
                                    div()
                                        .truncate()
                                        .text_step(theme::DISPLAY)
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
                        .right_5()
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

fn favorite(game: Game, width: Pixels, cx: &mut App) -> impl IntoElement + use<> {
    let id = game.id;
    let cover = widgets::cover(&game.data, width, cx);
    let title = game.data.title;
    motion::draw(move |w, cx| {
        w.with_id(("pin-card", id as u64), |w| {
            let (pointer, over, press) = motion::pointer(w, cx);
            let t = motion::enter("pin-in", motion::MEDIUM, w, cx);
            motion::track(v_flex().id(("pin", id as u64)), pointer)
                .relative()
                .w(width)
                .flex_none()
                .gap_1()
                .top(motion::distance(cx, 5. * (1. - t) - 3. * over + 2. * press))
                .opacity(t)
                .cursor_pointer()
                .child(cover)
                .child(
                    div()
                        .absolute()
                        .top_1()
                        .right_1()
                        .size(px(24.))
                        .rounded(theme::RADIUS_SM)
                        .bg(color(theme::BACKGROUND).opacity(0.85))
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
                        .text_step(theme::CAPTION)
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(title.clone()),
                )
                .hint(title)
                .on_click(move |_, _, cx| AppState::open_game(id, cx))
        })
    })
}

pub(super) fn favorites(pins: &[i64], width: Pixels, w: &mut Window, cx: &mut App) -> Div {
    let available = width - px(40.);
    let slots = ((available + px(12.)) / px(124.)).ceil().max(1.) as usize;
    let cover = ((available + px(12.)) / slots as f32 - px(12.)).min(px(110.));
    let page = w.use_keyed_state(
        (
            "pins-page",
            pins.first().copied().unwrap_or_default() as u64,
        ),
        cx,
        |_, _| 0usize,
    );
    let last = pins.len().saturating_sub(1) / slots;
    let index = (*page.read(cx)).min(last);
    let arrow = |step: isize, icon, label: &'static str| {
        let page = page.clone();
        let next = index.saturating_add_signed(step).min(last);
        widgets::icon_only(Button::new(label).glassy(), icon, 26.)
            .tooltip(label)
            .disabled(index == next)
            .on_click(move |_, _, cx| {
                page.update(cx, |p, cx| {
                    *p = next;
                    cx.notify()
                })
            })
    };
    let cards = pins
        .iter()
        .skip(index * slots)
        .take(slots)
        .filter_map(|&id| {
            AppState::get(cx)
                .game(id)
                .cloned()
                .map(|game| favorite(game, cover, cx))
        })
        .collect::<Vec<_>>();
    let empty = AppState::get(cx).library.games.is_empty();
    panel()
        .flex_1()
        .min_w_0()
        .h(HEIGHT)
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .child(
                    Icon::new(IconName::StarFill)
                        .size(px(17.))
                        .text_color(color(theme::GOLD)),
                )
                .child(section_title("Favoritos"))
                .child(detail(pins.len().to_string()))
                .child(div().flex_1())
                .when(last > 0, |el| {
                    el.child(arrow(-1, IconName::ChevronLeft, "Favoritos anteriores"))
                        .child(arrow(1, IconName::ChevronRight, "Próximos favoritos"))
                })
                .when(!empty, |el| {
                    el.child(
                        Button::new("favorite-picker")
                            .glassy()
                            .icon(IconName::Plus)
                            .label("Fixar jogo")
                            .on_click(|_, w, cx| Picker::open(w, cx)),
                    )
                }),
        )
        .when(!cards.is_empty(), |el| {
            el.child(h_flex().flex_1().gap(px(12.)).children(cards))
        })
        .when(pins.is_empty(), |el| {
            el.child(
                v_flex()
                    .flex_1()
                    .justify_center()
                    .items_center()
                    .gap_2()
                    .child(
                        Icon::new(IconName::Star)
                            .size(px(30.))
                            .text_color(color(theme::GOLD)),
                    )
                    .child(widgets::block_title("Seus jogos favoritos"))
                    .child(detail(if empty {
                        "Adicione jogos ao Backlog para começar."
                    } else {
                        "Use “Fixar jogo” para escolher os destaques do perfil."
                    })),
            )
        })
}

pub(super) fn playing(stats: &Stats, width: Pixels, cx: &mut App) -> Div {
    let rows = stats
        .playing
        .iter()
        .take(3)
        .filter_map(|&id| {
            let game = AppState::get(cx).game(id)?.data.clone();
            let cover = widgets::cover(&game, px(34.), cx);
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
    panel()
        .flex_none()
        .w(width)
        .h(HEIGHT)
        .gap_3()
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
                .when(stats.playing.len() > 3, |el| {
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
        .children(rows)
}

struct Picker {
    search: Entity<InputState>,
    _changed: Subscription,
}
impl Picker {
    fn open(w: &mut Window, cx: &mut App) {
        let search = text_input("", "Buscar no catálogo", w, cx);
        let focus = search.clone();
        let picker = cx.new(|cx| Self {
            _changed: link::on_typing(&search, cx),
            search,
        });
        widgets::open_dialog(w, cx, move |dialog, _, _| {
            dialog
                .title(widgets::dialog_title("Fixar favoritos", None))
                .centered()
                .w(theme::DIALOG_SM)
                .child(picker.clone())
        });
        w.defer(cx, move |w, cx| {
            focus.update(cx, |input, cx| input.focus(w, cx))
        });
    }
}
impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value();
        let mut games = AppState::get(cx)
            .library
            .games
            .iter()
            .filter(|g| format::matches(&g.data.title, &query));
        let shown: Vec<_> = games.by_ref().take(link::MAX_RESULTS).cloned().collect();
        let cut = games.next().is_some();
        let rows = shown
            .into_iter()
            .map(|game| {
                let id = game.id;
                let active = pinned(&game, cx);
                let system = game.data.platform.as_deref().unwrap_or_default().to_owned();
                link::result_row(("pin-choice", id as u64))
                    .child(widgets::cover(&game.data, px(32.), cx))
                    .child(link::names(
                        widgets::highlight(game.data.title, &query),
                        system,
                    ))
                    .child(
                        Icon::new(if active {
                            IconName::StarFill
                        } else {
                            IconName::Star
                        })
                        .size_5()
                        .text_color(color(if active {
                            theme::GOLD
                        } else {
                            theme::MUTED
                        })),
                    )
                    .on_click(cx.listener(move |_, _, w, cx| {
                        toggle(id, w, cx);
                        cx.notify()
                    }))
                    .into_any_element()
            })
            .collect();
        v_flex()
            .gap_3()
            .child(
                Input::new(&self.search)
                    .prefix(Icon::new(IconName::Search).size_4())
                    .cleanable(true),
            )
            .child(link::result_list(rows, cut))
    }
}
