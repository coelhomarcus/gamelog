//! Where the window is: the pages, the history of the arrows and the tabs of the settings.

use gpui_kit::{App, Context};
use uroboros_shared::GameStatus;

use super::{AppState, SettingsTab};
use crate::nav::{Route, Tab};

impl AppState {
    pub fn navigate(route: Route, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            if state.route != route {
                state.history.leave(state.route);
            }
            state.show(route, cx);
        });
    }

    /// Opens a tab where it was left.
    pub fn open_tab(tab: Tab, cx: &mut App) {
        let state = Self::get(cx);
        let target = state.history.target(tab, state.route);
        Self::navigate(target, cx);
    }

    pub fn back(cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            if let Some(route) = state.history.back(state.route) {
                state.show(route, cx);
            }
        });
    }

    /// Opens the page of a catalogue game: among the wishes when it is only wished for, else in
    /// the diary.
    pub fn open_game(id: i64, cx: &mut App) {
        let state = Self::get(cx);
        let is_only_wished = (state.game(id)).is_some_and(|game| {
            game.data.status == Some(GameStatus::Wishlist) && state.finished_of(id).next().is_none()
        });
        let page = match is_only_wished {
            true => Route::Wished(id),
            false => Route::Game(id),
        };
        Self::navigate(page, cx);
    }

    /// From a game to the wall of covers of `tab` it was opened on, as the user left it.
    pub fn back_to_wall(tab: Tab, cx: &mut App) {
        match Self::get(cx).history.wall(tab) {
            (_, true) => Self::back(cx),
            (route, false) => Self::navigate(route, cx),
        }
    }

    pub fn forward(cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            if let Some(route) = state.history.forward(state.route) {
                state.show(route, cx);
            }
        });
    }

    /// Leaves the page of a game being removed, for good.
    pub fn leave_game(id: i64, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            for page in [Route::Game(id), Route::Wished(id)] {
                state.history.forget(page, state.route);
                if state.route == page {
                    let fallback = page.tab().map_or(Route::Catalogue, Tab::start);
                    let previous = state.history.back(page).unwrap_or(fallback);
                    state.history.forget(page, previous);
                    state.show(previous, cx);
                }
            }
        });
    }

    fn show(&mut self, route: Route, cx: &mut Context<Self>) {
        if self.route != route {
            self.route = route;
            // What was not saved of it stays behind.
            self.placing_logo = None;
            cx.notify();
        }
        if let Some(id) = self.page_game(route) {
            self.load_game_page(id, cx);
        }
    }

    /// The catalogue game whose page a route shows: in the diary or among the wishes.
    pub(super) fn page_game(&self, route: Route) -> Option<i64> {
        match route {
            Route::Game(id) | Route::Wished(id) => Some(id),
            _ => None,
        }
    }

    pub fn open_settings(tab: SettingsTab, cx: &mut App) {
        Self::global(cx).update(cx, |state, cx| {
            state.settings_tab = tab;
            cx.notify();
        });
        Self::navigate(Route::Settings, cx);
    }
}
