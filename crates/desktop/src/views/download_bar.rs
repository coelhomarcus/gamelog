//! The bar at the foot of the window, on every screen: add a game where the tab keeps them, how the
//! downloads are going and the friends. A click in the middle opens the page of the downloads.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    progress::Progress,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::GameStatus;

use crate::{
    downloads::{Downloads, Stage},
    format,
    nav::{Route, Tab},
    state::{AppState, Phase},
    theme::{self, TypeScale as _, color},
    views::{add_game::AddGame, add_pc_game::AddPcGame, friends},
};

pub const HEIGHT: Pixels = px(42.);
/// Of the middle, the same whatever it says, so that it does not move as the numbers change.
const STATUS_WIDTH: Pixels = px(460.);

/// Each tab adds a game to what it shows: the library to this computer, the diary to a shelf, the
/// store and the wishes to the wishes. The accounts bring their games by themselves.
fn add_button(tab: Option<Tab>) -> Option<Button> {
    let (label, add): (&str, fn(&mut Window, &mut App)) = match tab? {
        Tab::Library => ("Adicionar jogo ao PC", AddPcGame::open),
        Tab::Diary => ("Adicionar ao Diário", |window, cx| {
            // On the shelf the user is looking at, when a game can be added there.
            let shelf = match AppState::get(cx).route {
                Route::Shelf(shelf) => shelf.status(),
                _ => None,
            };
            AddGame::open(shelf.unwrap_or(GameStatus::Backlog), window, cx);
        }),
        Tab::Store | Tab::Wishes => ("Adicionar aos desejados", |window, cx| {
            AddGame::open(GameStatus::Wishlist, window, cx);
        }),
        Tab::Accounts => return None,
    };
    let button = Button::new("bar-add")
        .small()
        .ghost()
        .icon(IconName::Plus)
        .label(label)
        .on_click(move |_, window, cx| add(window, cx));
    Some(button)
}

pub fn render(cx: &App) -> impl IntoElement + use<> {
    let state = AppState::get(cx);
    let is_ready = state.phase == Phase::Ready;
    let active = state.route == Route::Downloads;
    h_flex()
        .flex_none()
        .w_full()
        .h(HEIGHT)
        .px_3()
        .gap_3()
        .border_t_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SIDEBAR))
        .child(
            h_flex()
                .flex_1()
                .children(add_button(state.route.tab()).filter(|_| is_ready)),
        )
        // The downloads are of the library, and go with it.
        .when(state.is_tab_on(Tab::Library), |this| {
            this.child(
                div()
                    .id("bar-downloads")
                    .flex_none()
                    .w(STATUS_WIDTH)
                    .h(px(32.))
                    .px_3()
                    .rounded(theme::RADIUS)
                    .cursor_pointer()
                    .when(active, |this| this.bg(color(theme::RAISED)))
                    .hover(|this| this.bg(color(theme::SURFACE)))
                    .on_click(|_, _, cx| AppState::navigate(Route::Downloads, cx))
                    .child(status(&state.downloads)),
            )
        })
        .child(
            h_flex()
                .flex_1()
                .justify_end()
                .children(friends::open_button(cx)),
        )
}

fn status(downloads: &Downloads) -> AnyElement {
    let muted = |text: String| {
        div()
            .flex_none()
            .text_step(theme::LABEL)
            .text_color(color(theme::MUTED))
            .child(text)
    };
    let Some(item) = downloads.current() else {
        let (icon, tint, text) = idle(downloads);
        return h_flex()
            .size_full()
            .justify_center()
            .gap_2()
            .text_step(theme::CAPTION)
            .text_color(color(tint))
            .child(Icon::new(icon).size_4())
            .child(text)
            .into_any_element();
    };
    let is_unpacking = item.stage == Stage::Unpacking;
    let numbers = if is_unpacking {
        "Extraindo".to_owned()
    } else if item.is_connecting() {
        "Conectando".to_owned()
    } else {
        [
            item.share()
                .map(|share| format!("{}%", format::percent(share))),
            Some(format!("{}/s", format::bytes(downloads.meter.speed()))),
            downloads.seconds_left().map(format::remaining),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ")
    };
    let others = downloads
        .waiting()
        .filter(|item| item.stage == Stage::Queued)
        .count();
    div()
        .size_full()
        .flex()
        .flex_col()
        .justify_center()
        .gap_1()
        .child(
            h_flex()
                .gap_2()
                .text_step(theme::CAPTION)
                .child(
                    Icon::new(IconName::Download)
                        .size_3p5()
                        .flex_none()
                        .text_color(color(theme::ACCENT)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(color(theme::STRONG))
                        .child(item.game.clone()),
                )
                .when(others > 0, |this| this.child(muted(format!("+{others}"))))
                .child(muted(numbers)),
        )
        .child(
            Progress::new("bar-progress")
                .value(item.share().unwrap_or(0.) * 100.)
                .loading(is_unpacking || item.share().is_none())
                .with_size(px(3.)),
        )
        .into_any_element()
}

/// What the bar says when nothing is coming.
fn idle(downloads: &Downloads) -> (IconName, theme::Tone, String) {
    let failed = downloads
        .waiting()
        .filter(|item| matches!(item.stage, Stage::Failed(_)))
        .count();
    if failed > 0 {
        let text = format::count(failed, "download parou", "downloads pararam");
        return (IconName::TriangleAlert, theme::GOLD, text);
    }
    match downloads.waiting().count() {
        0 => (
            IconName::Download,
            theme::MUTED,
            "Gerenciar downloads".into(),
        ),
        count => (
            IconName::Pause,
            theme::MUTED,
            format::count(count, "download pausado", "downloads pausados"),
        ),
    }
}
