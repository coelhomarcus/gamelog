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
    owned::{self, Entry, Source},
    playing::{Played, Stage},
    state::{AppState, Loaded, Phase, flatten},
    systems::{self, SYSTEMS},
    theme::{self, TypeScale as _, color},
    views::{game_form::text_input, tile_menu::TileMenu},
    widgets::{Shape, artwork, game_icon, placeholder, system_icon},
};

/// All lines have this height, so that only those in sight are built.
const LINE: Pixels = px(30.);

/// What an icon is looked up by.
type IconOf = (String, Option<i64>);

pub struct LibrarySidebar {
    filter: Entity<InputState>,
    show: Show,
    /// Only the games that come this way. None: all of them.
    sources: Vec<Source>,
    /// Only the games of these systems, by code. None: all of them.
    systems: Vec<&'static str>,
    /// The filters beyond the name are open below it.
    is_panel_open: bool,
    /// The ways and systems the library has games of, and how many, to offer as filters.
    found_sources: Vec<(Source, usize)>,
    found_systems: Vec<(&'static str, usize)>,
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
            show: Show::All,
            sources: Vec::new(),
            systems: Vec::new(),
            is_panel_open: false,
            found_sources: Vec::new(),
            found_systems: Vec::new(),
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
        self.found_sources = (Source::ALL.into_iter())
            .map(|source| {
                let count = (entries.iter())
                    .filter(|entry| entry.sources.contains(&source))
                    .count();
                (source, count)
            })
            .filter(|(_, count)| *count > 0)
            .collect();
        self.found_systems = (SYSTEMS.iter())
            .map(|system| {
                let count = (entries.iter())
                    .filter(|entry| entry.system == Some(system.code))
                    .count();
                (system.code, count)
            })
            .filter(|(_, count)| *count > 0)
            .collect();
        // A filter of what the library no longer has would hide everything, with no chip to undo it.
        let found = &self.found_sources;
        (self.sources).retain(|source| found.iter().any(|(found, _)| found == source));
        let found = &self.found_systems;
        (self.systems).retain(|system| found.iter().any(|(found, _)| found == system));
        entries.retain(|entry| {
            (!is_filtered || format::matches(&entry.title, &query))
                && self.show.admits(entry)
                && (self.sources.is_empty()
                    || entry
                        .sources
                        .iter()
                        .any(|source| self.sources.contains(source)))
                && (self.systems.is_empty()
                    || entry
                        .system
                        .is_some_and(|system| self.systems.contains(&system)))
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
    ) -> Stateful<Div> {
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

    /// Whether anything beyond the name narrows the list.
    fn has_filters(&self) -> bool {
        self.show != Show::All || !self.sources.is_empty() || !self.systems.is_empty()
    }

    fn clear_filters(&mut self, cx: &mut Context<Self>) {
        self.show = Show::All;
        self.sources.clear();
        self.systems.clear();
        self.back_to_top(cx);
    }

    /// The filters beyond the name, as Steam has them below its search: each group narrows the
    /// list, and within one any chip that is on lets a game in.
    fn panel(&self, cx: &mut Context<Self>) -> Div {
        let shows = Show::ALL.map(|show| {
            chip(("show", show as usize), self.show == show)
                .child(show.label())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.show = show;
                    this.back_to_top(cx);
                }))
        });
        let sources = (self.found_sources.iter()).map(|&(source, count)| {
            let is_on = self.sources.contains(&source);
            chip(("source", source as usize), is_on)
                .child(source_label(source))
                .child(chip_count(count, is_on))
                .on_click(cx.listener(move |this, _, _, cx| {
                    flip(&mut this.sources, source);
                    this.back_to_top(cx);
                }))
        });
        let systems = (self.found_systems.iter()).map(|&(code, count)| {
            let is_on = self.systems.contains(&code);
            let name = systems::find(code).map_or(code, |system| system.name);
            chip(SharedString::from(format!("system-{code}")), is_on)
                .children(system_icon(code))
                .child(code)
                .child(chip_count(count, is_on))
                .tooltip(move |window, cx| Tooltip::new(name).build(window, cx))
                .on_click(cx.listener(move |this, _, _, cx| {
                    flip(&mut this.systems, code);
                    this.back_to_top(cx);
                }))
        });
        let has_filters = self.has_filters();
        v_flex()
            .flex_none()
            .mx_3()
            .mb_2()
            .p_3()
            .gap_3()
            .rounded(theme::RADIUS)
            .bg(color(theme::RAISED))
            .child(group("Mostrar", shows))
            // One way alone filters nothing.
            .when(self.found_sources.len() > 1, |this| {
                this.child(group("Origem", sources))
            })
            .when(self.found_systems.len() > 1, |this| {
                this.child(group("Sistema", systems))
            })
            .when(has_filters, |this| {
                this.child(
                    h_flex()
                        .id("clear-filters")
                        .gap_1p5()
                        .text_step(theme::LABEL)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(color(theme::MUTED))
                        .cursor_pointer()
                        .hover(|this| this.text_color(color(theme::STRONG)))
                        .child(Icon::new(IconName::X).size_3p5())
                        .child("Limpar filtros")
                        .on_click(cx.listener(|this, _, _, cx| this.clear_filters(cx))),
                )
            })
    }
}

/// Which games, by whether this computer starts them now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Show {
    All,
    Installed,
    NotInstalled,
}

impl Show {
    const ALL: [Self; 3] = [Self::All, Self::Installed, Self::NotInstalled];

    fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Installed => "Instalados",
            Self::NotInstalled => "Não instalados",
        }
    }

    fn admits(self, entry: &Entry) -> bool {
        match self {
            Self::All => true,
            Self::Installed => entry.is_installed,
            Self::NotInstalled => !entry.is_installed,
        }
    }
}

fn source_label(source: Source) -> &'static str {
    match source {
        Source::Steam => "Steam",
        Source::Jast => "JAST Store",
        Source::Program => "Programas",
        Source::Emulator => "Emuladores",
    }
}

/// Puts `item` in the list, or takes it out.
fn flip<T: PartialEq>(list: &mut Vec<T>, item: T) {
    match list.iter().position(|other| *other == item) {
        Some(at) => {
            list.remove(at);
        }
        None => list.push(item),
    }
}

fn group(label: &'static str, chips: impl IntoIterator<Item = Stateful<Div>>) -> Div {
    v_flex()
        .gap_1p5()
        .child(
            div()
                .text_step(theme::LABEL)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::MUTED))
                .child(label),
        )
        .child(h_flex().flex_wrap().gap_1p5().children(chips))
}

/// A filter that is on or off.
fn chip(id: impl Into<ElementId>, is_on: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .flex_none()
        .h(px(26.))
        .px_2p5()
        .gap_1p5()
        .rounded(theme::RADIUS_SM)
        .border_1()
        .text_step(theme::LABEL)
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|this| {
            if is_on {
                this.bg(color(theme::PRIMARY))
                    .border_color(color(theme::PRIMARY))
                    .text_color(color(theme::ON_PRIMARY))
                    // Without a hover style GPUI misses the pointer leaving.
                    .hover(|this| this)
            } else {
                this.border_color(color(theme::BORDER))
                    .text_color(color(theme::TEXT))
                    .hover(|this| {
                        this.bg(color(theme::RAISED_HOVER))
                            .text_color(color(theme::STRONG))
                    })
            }
        })
}

fn chip_count(count: usize, is_on: bool) -> Div {
    div()
        .text_color(color(if is_on {
            theme::ON_PRIMARY
        } else {
            theme::MUTED
        }))
        .opacity(if is_on { 0.7 } else { 1. })
        .child(count.to_string())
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
                    .text_step(theme::LABEL)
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
        let is_filtered = !self.filter.read(cx).value().trim().is_empty() || self.has_filters();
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
                        .prefix(Icon::new(IconName::Search).size_3p5())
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
            .child(
                self.switch(
                    IconName::SlidersHorizontal,
                    "Filtros",
                    self.is_panel_open,
                    |this| this.is_panel_open = !this.is_panel_open,
                    cx,
                )
                // Closed, the button still says the list is narrowed.
                .when(!self.is_panel_open && self.has_filters(), |this| {
                    this.text_color(color(theme::ACCENT))
                        .bg(color(theme::SELECTED))
                }),
            );
        let panel = self.is_panel_open.then(|| self.panel(cx));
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
            .children(panel)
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
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(empty),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        list.track_scroll(&self.scroll)
                            .size_full()
                            .pb_3()
                            .pr(theme::SCROLL_GUTTER),
                    )
                    .vertical_scrollbar(&self.scroll),
            )
    }
}
