//! The carousel on top of the home page: the game last played on this computer, ready to start
//! again, then the games the user is in the middle of or, without any, the last finished. Only one
//! that is running is said to be open: being on the shelf "Jogando" is about the diary.

use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, GameStatus};

use crate::{
    format,
    nav::Route,
    owned,
    playing::Played,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::tiles,
    widgets::{
        Backdrop, ICON_BUTTON, aspect_ratio, backdrop, icon_only, no_art, placeholder, play_button,
        stars, system_tag,
    },
};

const MIN_HEIGHT: Pixels = px(260.);
const MAX_HEIGHT: Pixels = px(340.);
/// Proportions of most banners. Every slide has the same height, whatever its art, so the page
/// below does not move when they change.
const RATIO: f32 = 3.1;
const RADIUS: Pixels = px(14.);
const BORDER: Pixels = px(1.);
/// The art ends inside the border. Under it, the art would show past the curve of the corners.
const ART_RADIUS: Pixels = px(13.);
/// How long a slide stays when the pointer is not on it.
const SHOWN_FOR: Duration = Duration::from_secs(7);
const FADE: Duration = Duration::from_millis(600);

pub struct Banner {
    current: usize,
    /// Stays under the current slide while that one fades in.
    previous: Option<usize>,
    /// Counts the changes, so that each one is a new animation.
    changes: usize,
    /// The slides wait while the pointer is on them, so they can be read and clicked.
    hovered: bool,
    /// The wait for the next slide. Dropping it cancels the change.
    rotation: Option<Task<()>>,
    _state_changed: Subscription,
}

struct Slide {
    game: Game,
    kind: SlideKind,
}

enum SlideKind {
    Finished(FinishedEntry),
    /// On the shelf "Jogando", which says nothing about being open now.
    Ongoing {
        minutes: i64,
    },
    /// The game last played here. `running` is when it started, while it runs.
    Resume {
        minutes: i64,
        last: DateTime<Utc>,
        running: Option<DateTime<Utc>>,
    },
}

impl Banner {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            current: 0,
            previous: None,
            changes: 0,
            hovered: false,
            rotation: None,
            _state_changed: cx.observe(&AppState::global(cx), |this, state, cx| {
                // Nobody reports the pointer leaving a banner that is no longer on screen.
                if state.read(cx).route != Route::Home {
                    this.hovered = false;
                    this.previous = None;
                    this.rotation = None;
                }
            }),
        }
    }

    fn show(&mut self, index: usize, cx: &mut Context<Self>) {
        // Whatever the reason for the change, the new slide gets its whole time.
        self.rotation = None;
        if index != self.current {
            self.previous = Some(self.current);
            self.current = index;
            self.changes += 1;
        }
        cx.notify();
    }

    fn schedule(&mut self, next: usize, cx: &mut Context<Self>) {
        if self.hovered || self.rotation.is_some() {
            return;
        }
        self.rotation = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SHOWN_FOR).await;
            this.update(cx, |this, cx| this.show(next, cx)).ok();
        }));
    }

    fn controls(&self, count: usize, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.current;
        let arrow = |id: &'static str, icon, tooltip: &'static str, target, cx: &Context<Self>| {
            icon_only(Button::new(id).ghost().small(), icon, ICON_BUTTON)
                .tooltip(tooltip)
                .on_click(cx.listener(move |this, _, _, cx| this.show(target, cx)))
        };
        let dots = (0..count).map(|index| {
            let selected = index == current;
            // The dot is small, so the area that takes the click is larger.
            h_flex()
                .id(("slide-dot", index))
                .group("slide-dot")
                .h(px(20.))
                .px(px(3.))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.show(index, cx)))
                .child(
                    div()
                        .h(px(6.))
                        .w(px(if selected { 18. } else { 6. }))
                        .rounded_full()
                        .bg(color(if selected {
                            theme::ACCENT
                        } else {
                            theme::MUTED
                        }))
                        .when(!selected, |this| {
                            this.group_hover("slide-dot", |this| this.bg(color(theme::STRONG)))
                        }),
                )
        });
        h_flex()
            .absolute()
            .right_4()
            .bottom_4()
            .px_1p5()
            .py_1()
            .gap_1()
            .rounded_full()
            .bg(color(theme::BACKGROUND).opacity(0.7))
            // A click here must not open the game behind.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(arrow(
                "previous-slide",
                IconName::ChevronLeft,
                "Anterior",
                (current + count - 1) % count,
                cx,
            ))
            .child(h_flex().children(dots))
            .child(arrow(
                "next-slide",
                IconName::ChevronRight,
                "Próximo",
                (current + 1) % count,
                cx,
            ))
    }
}

impl Render for Banner {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let slides = slides(AppState::get(cx));
        let count = slides.len();
        // The library may have been reloaded with fewer games.
        self.current = self.current.min(count.saturating_sub(1));
        let Some(slide) = slides.get(self.current) else {
            return div();
        };
        let next = (self.current + 1) % count;
        if count > 1 {
            self.schedule(next, cx);
            // Starts the download of the next art before its turn.
            backdrop(&slides[next].game.data, cx);
        } else {
            self.rotation = None;
        }

        let width = tiles::content_width(window);
        let height = (width / RATIO).clamp(MIN_HEIGHT, MAX_HEIGHT);
        let art = size(width - BORDER * 2., height - BORDER * 2.);
        let below = self
            .previous
            .filter(|previous| *previous != self.current)
            .and_then(|previous| slides.get(previous))
            .map(|slide| layer(slide, None, art, cx));
        let button = resume_button(slide, cx).map(IntoElement::into_any_element);
        let front = layer(slide, button, art, cx);
        let front = if below.is_some() {
            front
                .with_animation(
                    ("slide", self.changes),
                    Animation::new(FADE).with_easing(ease_in_out),
                    |this, delta| this.opacity(delta),
                )
                .into_any_element()
        } else {
            front.into_any_element()
        };
        let controls = (count > 1).then(|| self.controls(count, cx));

        let game_id = slide.game.id;
        div().flex_none().w_full().child(
            div()
                .id("banner")
                .group("banner")
                .relative()
                .w_full()
                .h(height)
                .rounded(RADIUS)
                .overflow_hidden()
                .cursor_pointer()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.hovered = *hovered;
                    this.rotation = None;
                    cx.notify();
                }))
                .on_click(move |_, _, cx| {
                    AppState::navigate(owned::game_route(game_id, AppState::get(cx)), cx);
                })
                .children(below)
                .child(front)
                .child(totals(AppState::get(cx)).absolute().left_6().bottom_6())
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(RADIUS)
                        .border_1()
                        .border_color(color(theme::BORDER))
                        .group_hover("banner", |this| this.border_color(color(theme::PRIMARY))),
                )
                .children(controls),
        )
    }
}

fn slides(state: &AppState) -> Vec<Slide> {
    let resume = resume(state);
    let resumed = resume.as_ref().map(|slide| slide.game.id);
    let mut slides: Vec<Slide> = resume.into_iter().collect();
    slides.extend(others(state, resumed));
    slides
}

/// The game of the catalogue played last on this computer, among those it can start.
fn resume(state: &AppState) -> Option<Slide> {
    let (game, last) = (state.library.games.iter())
        .filter(|game| state.can_play(game.id))
        .filter_map(|game| Some((game, state.last_played(game.id)?)))
        .max_by_key(|(_, last)| *last)?;
    let measured: i64 = (state.sessions_of(game.id))
        .map(|session| session.data.minutes())
        .sum();
    let minutes = match measured {
        0 => (state.platform_games_of(game.id))
            .map(|linked| linked.playtime_minutes)
            .sum(),
        measured => measured,
    };
    Some(Slide {
        game: game.clone(),
        kind: SlideKind::Resume {
            minutes,
            last,
            running: state.playing_since(game.id),
        },
    })
}

fn others(state: &AppState, resumed: Option<i64>) -> Vec<Slide> {
    let playing: Vec<_> = state
        .library
        .games
        .iter()
        .filter(|game| game.data.status == Some(GameStatus::Playing) && Some(game.id) != resumed)
        .map(|game| Slide {
            game: game.clone(),
            kind: SlideKind::Ongoing {
                minutes: state
                    .platform_games_of(game.id)
                    .map(|linked| linked.playtime_minutes)
                    .sum(),
            },
        })
        .collect();
    if !playing.is_empty() {
        return playing;
    }
    // The library comes with the latest finish first.
    let finished = (state.library.finished.first())
        .filter(|entry| Some(entry.data.game_id) != resumed)
        .and_then(|entry| {
            Some(Slide {
                game: state.game(entry.data.game_id)?.clone(),
                kind: SlideKind::Finished(entry.clone()),
            })
        });
    finished.into_iter().collect()
}

/// A slide: the art of the game with its title and details over it. Only the one in front has its
/// `button`: behind it, the button would still take the clicks without being seen.
fn layer(slide: &Slide, button: Option<AnyElement>, space: Size<Pixels>, cx: &mut App) -> Div {
    let Size { width, height } = space;
    let dark = color(theme::SURFACE);
    let art = match backdrop(&slide.game.data, cx) {
        // Banners come in many proportions. When the height is not enough for the art to fill the
        // width it takes only part of it, instead of being cropped to a strip.
        Some(Backdrop::Banner(image)) => {
            let art_width = height * aspect_ratio(&image);
            // Art that stops inside the corner would leave it square, so it is stretched to the end.
            let fills = art_width > width - ART_RADIUS;
            let art_width = if fills { width } else { art_width };
            let art = div()
                .absolute()
                .top_0()
                .right_0()
                .w(art_width)
                .h_full()
                .child(
                    img(image)
                        .size_full()
                        .when(!fills, |this| this.rounded_r(ART_RADIUS))
                        .when(fills, |this| this.rounded(ART_RADIUS))
                        .object_fit(ObjectFit::Cover),
                )
                // Melts the edge of the art into the side that has the text.
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .when(fills, |this| this.rounded_l(ART_RADIUS))
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(dark, 0.),
                            linear_color_stop(dark.opacity(0.), 0.6),
                        )),
                );
            Some(art)
        }
        Some(Backdrop::Blur(image)) => Some(
            div()
                .absolute()
                .inset_0()
                .child(
                    img(image)
                        .size_full()
                        .rounded(ART_RADIUS)
                        .object_fit(ObjectFit::Cover),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(ART_RADIUS)
                        .bg(linear_gradient(
                            90.,
                            linear_color_stop(dark.opacity(0.9), 0.),
                            linear_color_stop(dark.opacity(0.3), 1.),
                        )),
                ),
        ),
        Some(Backdrop::Loading) => Some(
            div()
                .absolute()
                .inset_0()
                .child(placeholder().size_full().rounded(ART_RADIUS)),
        ),
        None => None,
    };

    let game = &slide.game.data;
    let details = h_flex().flex_wrap().gap_3();
    let (label, tint, details) = match &slide.kind {
        SlideKind::Finished(entry) => (
            "Último zerado",
            theme::ACCENT,
            details
                .children(entry.data.finished_on.map(format::date))
                .children(format::duration(&entry.data).map(format::days))
                .children(entry.data.platform.clone().map(system_tag))
                .children(entry.data.rating.map(|rating| stars(rating, px(15.)))),
        ),
        SlideKind::Resume {
            minutes,
            running: Some(since),
            ..
        } => (
            "Aberto agora",
            theme::SUCCESS,
            details
                .child(format!(
                    "Há {}",
                    format::minutes((Utc::now() - *since).num_minutes())
                ))
                .children((*minutes > 0).then(|| format!("{} de jogo", format::minutes(*minutes))))
                .children(game.platform.clone().map(system_tag)),
        ),
        SlideKind::Resume { minutes, last, .. } => (
            "Continuar jogando",
            theme::ACCENT,
            details
                .child(format!(
                    "Jogado em {}",
                    format::date(last.with_timezone(&Local).date_naive())
                ))
                .children((*minutes > 0).then(|| format!("{} de jogo", format::minutes(*minutes))))
                .children(game.platform.clone().map(system_tag)),
        ),
        SlideKind::Ongoing { minutes } => (
            "Em andamento",
            theme::ACCENT,
            details
                .children(
                    game.started_on
                        .map(|date| format!("Começou em {}", format::date(date))),
                )
                .children((*minutes > 0).then(|| format!("{} de jogo", format::playtime(*minutes))))
                .children(game.platform.clone().map(system_tag)),
        ),
    };
    let heading = v_flex()
        .absolute()
        .top_6()
        .left_6()
        .max_w(width * 0.5)
        .gap_2()
        .child(
            div()
                .text_sm()
                .text_color(color(tint))
                .font_weight(FontWeight::SEMIBOLD)
                .child(label),
        )
        .child(
            div()
                .text_step(theme::TITLE)
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .line_clamp(2)
                .child(game.title.clone()),
        )
        .child(details)
        .children(button);

    div()
        .absolute()
        .inset(BORDER)
        .rounded(ART_RADIUS)
        .map(|this| match art {
            Some(art) => this.bg(dark).child(art),
            None => this.bg(no_art()),
        })
        .child(heading)
}

/// "Jogar", on the game last played, or what stops it while it runs.
fn resume_button(slide: &Slide, cx: &App) -> Option<impl IntoElement + use<>> {
    let SlideKind::Resume { .. } = slide.kind else {
        return None;
    };
    Some(
        h_flex()
            .pt_2()
            // A click here must not open the game behind.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(play_button("resume", Played::Game(slide.game.id), cx)),
    )
}

fn totals(state: &AppState) -> Div {
    let this_year = Local::now().year();
    let in_year = state
        .library
        .finished
        .iter()
        .filter_map(|entry| entry.data.finished_on)
        .filter(|date| date.year() == this_year)
        .count();
    let numbers = [
        (state.library.finished.len(), "zerados".to_owned()),
        (in_year, format!("em {this_year}")),
        (
            state.count_with_status(GameStatus::Playing),
            "em andamento".to_owned(),
        ),
    ];
    h_flex().gap_8().children(numbers.map(|(number, label)| {
        v_flex()
            .child(
                div()
                    .text_step(theme::TITLE)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .child(number.to_string()),
            )
            .child(div().text_sm().child(label))
    }))
}
