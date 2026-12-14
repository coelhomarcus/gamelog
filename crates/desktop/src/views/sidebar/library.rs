//! The bar of the library, as Steam has it: every game this computer starts or can install, one
//! click from its page. What is not installed is dimmer.

use std::{cmp::Reverse, collections::HashMap, ops::Range};

use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Platform;

use super::{THUMB, count, heading, item, lit, row};
use crate::{
    format,
    nav::{Owned, Route},
    owned::{self, Entry},
    playing::{Played, Stage},
    state::{AppState, Loaded, Phase, flatten},
    theme::{self, color},
    views::{game_form::text_input, tile_menu::TileMenu},
    widgets::{Shape, artwork, game_icon, placeholder},
};

/// All lines have this height, so that only those in sight are built.
const LINE: Pixels = px(30.);

/// What an icon is looked up by.
type IconOf = (String, Option<i64>);

pub struct LibrarySidebar {
    filter: Entity<InputState>,
    /// Only what this computer starts now.
    only_installed: bool,
    /// The last played first, instead of by name.
    by_recent: bool,
    entries: Vec<Entry>,
    /// Something changed since `entries` was worked out. The window is drawn again for every image
    /// that arrives and every move of a scrollbar, which change nothing here.
    stale: bool,
    /// The icons looked up for the lines that were in sight and had none, by title and Steam app.
    icons: HashMap<IconOf, Loaded<Option<String>>>,
    /// How many of the games are installed, whatever the filter.
    installed: usize,
    scroll: UniformListScrollHandle,
    _filter_changed: Subscription,
    _state_changed: Subscription,
}

impl LibrarySidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = text_input("", "Filtrar", window, cx);
        Self {
            _filter_changed: cx.subscribe(&filter, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.back_to_top(cx);
                }
            }),
            _state_changed: cx.observe(&AppState::global(cx), |this, _, _| this.stale = true),
            filter,
            only_installed: false,
            by_recent: false,
            entries: Vec::new(),
            stale: true,
            icons: HashMap::new(),
            installed: 0,
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn back_to_top(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn refresh(&mut self, cx: &App) {
        if !std::mem::replace(&mut self.stale, false) {
            return;
        }
        let state = AppState::get(cx);
        let query = self.filter.read(cx).value();
        let is_filtered = !query.trim().is_empty();
        let mut entries = owned::entries(state);
        self.installed = entries.iter().filter(|entry| entry.is_installed).count();
        entries.retain(|entry| {
            (!is_filtered || format::matches(&entry.title, &query))
                && (!self.only_installed || entry.is_installed)
        });
        entries.sort_by_cached_key(|entry| {
            let played = self.by_recent.then_some(entry.last_played);
            (Reverse(played), format::fold(&entry.title))
        });
        self.entries = entries;
    }

    /// The icon of a line about to be drawn, as far as it is known. One no store gives is looked up.
    fn icon_of(&mut self, entry: &Entry, cx: &mut Context<Self>) -> Loaded<Option<String>> {
        if let Some(url) = &entry.icon_url {
            return Loaded::Ready(Some(url.clone()));
        }
        let key = (entry.icon_title.clone(), entry.steam_app);
        if let Some(icon) = self.icons.get(&key) {
            return icon.clone();
        }
        let state = AppState::get(cx);
        let (true, Some(api)) = (state.integrations.steamgriddb, state.api()) else {
            return Loaded::Ready(None);
        };
        self.icons.insert(key.clone(), Loaded::Pending);
        let request = api.spawn({
            let (title, app) = key.clone();
            move |api| api.icon(title, app)
        });
        cx.spawn(async move |this, cx| {
            let icon = match flatten(request.await) {
                Ok(url) => Loaded::Ready(url),
                Err(error) => Loaded::Failed(error.to_string().into()),
            };
            this.update(cx, |this, cx| {
                this.icons.insert(key, icon);
                cx.notify();
            })
            .ok();
        })
        .detach();
        Loaded::Pending
    }

    /// The buttons beside the filter.
    fn switch(
        &self,
        icon: IconName,
        hint: &'static str,
        on: bool,
        flip: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .id(hint)
            .flex_none()
            .size(px(26.))
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .cursor_pointer()
            .text_color(color(if on { theme::ACCENT } else { theme::MUTED }))
            .when(on, |this| this.bg(color(theme::SELECTED)))
            .hover(|this| this.text_color(color(theme::STRONG)))
            .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                flip(this);
                this.back_to_top(cx);
            }))
            .child(Icon::new(icon).size_4())
    }
}

fn entry_line(
    index: usize,
    entry: &Entry,
    icon: Loaded<Option<String>>,
    cx: &mut App,
) -> AnyElement {
    let state = AppState::get(cx);
    let owned = entry.owned;
    let route = Route::Owned(owned);
    let active = state.route == route;
    let played = match owned {
        Owned::Game(id) => Some(Played::Game(id)),
        Owned::Steam(app) => Some(Played::App(app)),
        Owned::Jast(_) => None,
    };
    let is_running = played.is_some_and(|played| state.stage_of(played) == Stage::Running);
    let since = match owned {
        Owned::Game(id) => state.playing_since(id),
        Owned::Steam(_) | Owned::Jast(_) => None,
    };
    let icon = match icon {
        Loaded::Pending => Some(div().flex_none().child(placeholder().size(THUMB))),
        Loaded::Ready(Some(url)) => game_icon(&url, THUMB, cx),
        Loaded::Ready(None) | Loaded::Failed(_) => None,
    };
    let image = icon.unwrap_or_else(|| {
        artwork(
            &entry.title,
            entry.image_url.as_deref(),
            entry.image_explicit,
            Shape::Square,
            THUMB,
            cx,
        )
    });
    let menu = match owned {
        Owned::Game(id) => TileMenu::game(id),
        Owned::Steam(id) => TileMenu::account(Platform::Steam, id.to_string(), None),
        Owned::Jast(id) => TileMenu::account(Platform::Jast, id.to_string(), None),
    };
    let (title, is_installed) = (entry.title.clone(), entry.is_installed);
    menu.on(("owned", index).into(), move |is_open| {
        row(("owned", index), active)
            .h(LINE)
            .when(!active && !is_installed, |this| {
                this.text_color(color(theme::MUTED))
            })
            .when(is_running, |this| this.text_color(color(theme::SUCCESS)))
            .on_click(move |_, _, cx| AppState::navigate(route, cx))
            .child(image)
            .child(div().flex_1().min_w_0().truncate().child(title))
            .children(since.map(|since| {
                div()
                    .flex_none()
                    .text_xs()
                    .child(format::minutes((Utc::now() - since).num_minutes()))
            }))
            .map(|this| lit(this, is_open))
    })
}

impl Render for LibrarySidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh(cx);
        let is_empty = self.entries.is_empty();
        let state = AppState::get(cx);
        let route = state.route;
        let is_loading = state.phase == Phase::Loading && is_empty;
        let is_filtered = !self.filter.read(cx).value().trim().is_empty() || self.only_installed;
        let pages = v_flex()
            .flex_none()
            .px_3()
            .pt_3()
            .gap_0p5()
            .child(item(Route::Home, "Página inicial", route))
            .child(item(Route::Installed, "Instalados", route).child(count(self.installed)));
        let filters = h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.filter)
                        .small()
                        .prefix(Icon::new(IconName::ListFilter).size_3p5())
                        .cleanable(true),
                ),
            )
            .child(self.switch(
                IconName::Clock,
                "Jogados por último primeiro",
                self.by_recent,
                |this| this.by_recent = !this.by_recent,
                cx,
            ))
            .child(self.switch(
                IconName::CirclePlay,
                "Só os instalados",
                self.only_installed,
                |this| this.only_installed = !this.only_installed,
                cx,
            ));
        let list = uniform_list(
            "owned-lines",
            self.entries.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let mut lines = Vec::new();
                for index in range {
                    let Some(entry) = this.entries.get(index).cloned() else {
                        continue;
                    };
                    let icon = this.icon_of(&entry, cx);
                    let line = entry_line(index, &entry, icon, cx);
                    lines.push(div().w_full().px_3().child(line));
                }
                lines
            }),
        );
        let empty = if is_filtered {
            "Nenhum jogo com esse filtro."
        } else {
            "Os jogos das contas Steam e JAST Store aparecem aqui depois de sincronizar. Os outros \
             entram por Adicionar jogo ao PC, na barra de baixo."
        };
        v_flex()
            .size_full()
            .child(pages)
            .child(heading("Jogos", Some(self.entries.len())).mx_3().mt_2())
            .child(filters)
            .when(is_loading, |this| {
                let lines = (0..8).map(|index| {
                    let width = 130. + (index % 3) as f32 * 34.;
                    placeholder().h(px(20.)).w(px(width))
                });
                this.child(v_flex().px_5().py_1().gap_2p5().children(lines))
            })
            .when(!is_loading && is_empty, |this| {
                this.child(
                    div()
                        .px_5()
                        .py_2()
                        .text_sm()
                        .text_color(color(theme::MUTED))
                        .child(empty),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list.track_scroll(&self.scroll).size_full().pb_3())
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
