//! Window frame: the tabs at the top, the sidebar of the current one, its page and the bar at the
//! foot.

use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Selectable as _, Sizable as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    hover_card::HoverCard,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, Store};

use crate::{
    images,
    nav::{Owned, Route, Shelf, Tab},
    owned::{self, Resolved},
    state::{AppState, Phase, notify_error},
    theme::{self, TypeScale as _, color},
    toast, update,
    views::{
        activity::ActivityView,
        backlog::BacklogView,
        download_bar,
        downloads::DownloadsView,
        finished::FinishedView,
        for_you::ForYouView,
        game_form::text_input,
        game_page,
        home::HomeView,
        installed::InstalledView,
        library::LibraryView,
        platforms::PlatformView,
        search::SearchView,
        settings::SettingsView,
        shop::ShopView,
        sidebar::{self, Sidebar},
        stats::StatsView,
        tiles,
        upcoming::UpcomingView,
        wishlist::WishlistView,
    },
    widgets::{ICON_BUTTON, REFRESH_TURN, empty_state, icon_only, page_icon, refresh_button},
};

const TITLE_BAR_HEIGHT: Pixels = px(40.);
const SEARCH_WIDTH: Pixels = px(420.);
/// Narrower, the name of the app gives its place to the search.
const ROOMY_WINDOW: Pixels = px(1180.);
/// Long enough for the pointer to cross from a tab to its menu. A menu opens at once, as in Steam.
const MENU_CLOSE_DELAY: Duration = Duration::from_millis(140);

/// Over the edge of the title bar instead of under it, so that the menu is close to its tab and the
/// pointer finds no gap on the way.
const MENU_OFFSET: Pixels = px(-4.);

/// Width of the current screen: what the sidebar leaves. The screens lay themselves out from it.
pub fn page_width(window: &Window) -> Pixels {
    window.viewport_size().width - sidebar::WIDTH
}

/// Drawn at [`LOGO_SIZE`], one pixel of the logo for each of the screen.
static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let svg = include_bytes!("../assets/logo_24.svg").to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg))
});

const LOGO_SIZE: Pixels = px(24.);

pub struct Shell {
    /// Takes the focus on a click outside any field, so the search bar lets go of it.
    focus_handle: FocusHandle,
    search_input: Entity<InputState>,
    sidebar: Entity<Sidebar>,
    home: Entity<HomeView>,
    library: Entity<LibraryView>,
    backlog: Entity<BacklogView>,
    installed: Entity<InstalledView>,
    downloads: Entity<DownloadsView>,
    /// In the order of [`Store::ALL`].
    shops: [Entity<ShopView>; Store::ALL.len()],
    for_you: Entity<ForYouView>,
    wishlist: Entity<WishlistView>,
    upcoming: Entity<UpcomingView>,
    search: Entity<SearchView>,
    activity: Entity<ActivityView>,
    finished: Entity<FinishedView>,
    stats: Entity<StatsView>,
    steam: Entity<PlatformView>,
    playstation: Entity<PlatformView>,
    vndb: Entity<PlatformView>,
    jast: Entity<PlatformView>,
    settings: Entity<SettingsView>,
    last_route: Route,
    /// The tab just clicked. Its menu would cover the page it opened, so it waits for the pointer
    /// to leave and come back.
    clicked_tab: Option<Tab>,
    /// How many times the menu of each tab was closed because another opened. Part of the name of
    /// the menu, so a new one starts closed and two are never on screen together.
    menu_closings: [u32; Tab::ALL.len()],
    /// The user asked to reload the catalogue and the answer has not arrived.
    reloading: bool,
    _state_changed: Subscription,
    _shortcuts: Subscription,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search_input = text_input("", "Buscar ou adicionar um jogo", window, cx);
        let input = search_input.downgrade();
        let shortcuts = cx.observe_keystrokes(move |_, event, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            let key = &event.keystroke;
            match key.key.as_str() {
                "k" if key.modifiers.control => {
                    input.update(cx, |input, cx| input.focus(window, cx)).ok();
                }
                "left" if key.modifiers.alt => AppState::back(cx),
                "right" if key.modifiers.alt => AppState::forward(cx),
                _ => {}
            }
        });
        Self {
            focus_handle: cx.focus_handle(),
            sidebar: cx.new(|cx| Sidebar::new(window, cx)),
            home: cx.new(HomeView::new),
            library: cx.new(LibraryView::new),
            backlog: cx.new(|_| BacklogView::new()),
            installed: cx.new(|_| InstalledView::new()),
            downloads: cx.new(|_| DownloadsView::new()),
            shops: Store::ALL.map(|store| cx.new(|_| ShopView::new(store))),
            for_you: cx.new(|_| ForYouView::new()),
            wishlist: cx.new(|_| WishlistView::new()),
            upcoming: cx.new(|_| UpcomingView::new()),
            search: cx.new(|cx| SearchView::new(search_input.clone(), cx)),
            activity: cx.new(|_| ActivityView::new()),
            finished: cx.new(|_| FinishedView::new()),
            stats: cx.new(|_| StatsView::default()),
            steam: cx.new(|cx| PlatformView::new(Platform::Steam, window, cx)),
            playstation: cx.new(|cx| PlatformView::new(Platform::Playstation, window, cx)),
            vndb: cx.new(|cx| PlatformView::new(Platform::Vndb, window, cx)),
            jast: cx.new(|cx| PlatformView::new(Platform::Jast, window, cx)),
            settings: cx.new(|cx| SettingsView::new(window, cx)),
            _state_changed: cx.observe_in(
                &AppState::global(cx),
                window,
                |this, state, window, cx| {
                    this.clear_stale_search(state.read(cx).route, window, cx);
                    // Every screen reads the state while rendering, so redraw them all.
                    cx.refresh_windows();
                },
            ),
            last_route: AppState::get(cx).route,
            clicked_tab: None,
            menu_closings: [0; Tab::ALL.len()],
            reloading: false,
            _shortcuts: shortcuts,
            search_input,
        }
    }

    /// Empties and leaves the search bar once the user moves on. A game opened from the results keeps
    /// the query, so that going back finds them again.
    fn clear_stale_search(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.last_route, route) == route {
            return;
        }
        if route != Route::Search && self.search_input.focus_handle(cx).is_focused(window) {
            window.blur(cx);
        }
        let in_use = matches!(route, Route::Search | Route::Game(_));
        if !in_use && !self.search_input.read(cx).value().is_empty() {
            self.search_input
                .update(cx, |input, cx| input.set_value("", window, cx));
            // Its results went with it, so there is nothing to go back to.
            AppState::global(cx).update(cx, |state, _| {
                state.history.forget(Route::Search, route);
            });
        }
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let route = state.route;
        let (can_go_back, can_go_forward) =
            (state.history.can_go_back(), state.history.can_go_forward());
        let is_roomy = window.viewport_size().width >= ROOMY_WINDOW;
        let is_empty = self.search_input.read(cx).value().is_empty();
        let shortcut = || {
            div()
                .px_1p5()
                .rounded(theme::RADIUS_XS)
                .border_1()
                .border_color(color(theme::BORDER))
                .text_xs()
                .text_color(color(theme::MUTED))
                .child("Ctrl K")
        };
        let brand = h_flex()
            .flex_none()
            .pl_4()
            .pr_2()
            .gap_2p5()
            .child(img(LOGO.clone()).size(LOGO_SIZE))
            .when(is_roomy, |this| {
                this.child(
                    div()
                        .text_step(theme::SECTION)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child("Uroboros"),
                )
            });
        // Without `occlude`, Windows takes the clicks as window dragging.
        let arrows = h_flex()
            .occlude()
            .flex_none()
            .mr_2()
            .gap_1()
            .child(
                icon_only(
                    Button::new("go-back").ghost(),
                    IconName::ArrowLeft,
                    NAV_BUTTON,
                )
                .tooltip("Voltar (Alt ←)")
                .disabled(!can_go_back)
                .on_click(|_, _, cx| AppState::back(cx)),
            )
            .child(
                icon_only(
                    Button::new("go-forward").ghost(),
                    IconName::ArrowRight,
                    NAV_BUTTON,
                )
                .tooltip("Avançar (Alt →)")
                .disabled(!can_go_forward)
                .on_click(|_, _, cx| AppState::forward(cx)),
            );
        let settings = icon_only(
            Button::new("settings")
                .ghost()
                .selected(route == Route::Settings),
            IconName::Settings,
            ICON_BUTTON,
        )
        .tooltip("Configurações")
        .on_click(|_, _, cx| AppState::navigate(Route::Settings, cx));
        let reload = refresh_button(Button::new("reload").small(), self.reloading, ICON_BUTTON)
            .tooltip("Recarregar o catálogo")
            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)));
        TitleBar::new()
            .h(TITLE_BAR_HEIGHT)
            .pl_0()
            .bg(color(theme::SIDEBAR))
            .border_color(color(theme::BORDER))
            .child(brand)
            .child(arrows)
            .child(
                h_flex()
                    .occlude()
                    .flex_none()
                    .h_full()
                    .children(Tab::ALL.map(|tab| self.tab_button(tab, route, cx))),
            )
            .child(
                h_flex().flex_1().min_w_0().px_4().justify_end().child(
                    div().occlude().w_full().max_w(SEARCH_WIDTH).child(
                        Input::new(&self.search_input)
                            .prefix(Icon::new(IconName::Search).size_4())
                            .cleanable(true)
                            .when(is_empty && is_roomy, |this| this.suffix(shortcut())),
                    ),
                ),
            )
            .child(
                h_flex()
                    .occlude()
                    .flex_none()
                    .pr_2()
                    .gap_2()
                    .children(update::ready_button(cx))
                    .child(reload)
                    .child(settings),
            )
    }

    /// Reads the catalogue again because the user asked, and says how it went.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if AppState::get(cx).api().is_none() {
            // The catalogue did not open: trying again is all there is to do.
            AppState::global(cx).update(cx, |state, cx| state.open_catalogue(cx));
            return;
        }
        if std::mem::replace(&mut self.reloading, true) {
            return;
        }
        cx.notify();
        images::forget_failures(cx);
        let request = AppState::global(cx).update(cx, |state, cx| state.fetch(cx));
        // The answer may take less than a blink, so the icon always completes a turn.
        let turn = cx.background_executor().timer(REFRESH_TURN);
        cx.spawn_in(window, async move |this, cx| {
            let result = request.await;
            turn.await;
            this.update_in(cx, |this, window, cx| {
                this.reloading = false;
                cx.notify();
                match result {
                    Ok(()) => toast::success("Catálogo atualizado", window, cx),
                    Err(error) => notify_error(error.to_string(), window, cx),
                }
            })
            .ok();
        })
        .detach();
    }

    fn content(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = AppState::get(cx);
        let route = state.route;
        if route == Route::Settings {
            return self.settings.clone().into_any_element();
        }
        match state.phase.clone() {
            Phase::Loading => tiles::skeleton(window).into_any_element(),
            Phase::Failed(message) => {
                empty_state(IconName::ServerOff, "Catálogo indisponível", message)
                    .child(
                        Button::new("retry")
                            .primary()
                            .label("Tentar de novo")
                            .loading(self.reloading)
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    )
                    .into_any_element()
            }
            Phase::Ready => match route {
                Route::Home => self.home.clone().into_any_element(),
                Route::Shelf(Shelf::Backlog) => self.backlog.clone().into_any_element(),
                Route::Catalogue | Route::Shelf(_) => self.library.clone().into_any_element(),
                Route::Owned(owned) => self.owned_page(owned, window, cx),
                Route::Installed => self.installed.clone().into_any_element(),
                Route::Downloads => self.downloads.clone().into_any_element(),
                Route::Shop(store) => self.shops[store as usize].clone().into_any_element(),
                Route::ForYou => self.for_you.clone().into_any_element(),
                Route::Wishlist => self.wishlist.clone().into_any_element(),
                Route::Upcoming => self.upcoming.clone().into_any_element(),
                Route::Search => self.search.clone().into_any_element(),
                Route::Activity => self.activity.clone().into_any_element(),
                Route::Finished(_) => self.finished.clone().into_any_element(),
                Route::Stats => self.stats.clone().into_any_element(),
                Route::Platform(Platform::Steam) => self.steam.clone().into_any_element(),
                Route::Platform(Platform::Vndb) => self.vndb.clone().into_any_element(),
                Route::Platform(Platform::Jast) => self.jast.clone().into_any_element(),
                Route::Platform(Platform::Playstation) => {
                    self.playstation.clone().into_any_element()
                }
                Route::Settings => self.settings.clone().into_any_element(),
                Route::Game(id) => game_page::render(id, window, cx),
            },
        }
    }

    /// A game of the library: its page in the catalogue, or the same page made of what its account
    /// and store say. Adding it to the diary turns the one into the other where it stands.
    fn owned_page(&self, owned: Owned, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let state = AppState::get(cx);
        match owned::resolve(owned, state) {
            Some(Resolved::Game(id)) => game_page::render(id, window, cx),
            Some(Resolved::Account(game)) => {
                let game = game.clone();
                game_page::account::render(&game, window, cx)
            }
            None => empty_state(
                IconName::Ghost,
                "Jogo não encontrado",
                "Ele pode ter saído da conta ou sido ocultado.",
            )
            .into_any_element(),
        }
    }
}

/// Side of the arrows, the easiest of the small buttons to miss.
const NAV_BUTTON: f32 = 25.;

impl Shell {
    /// The menu that lingers while the pointer crosses to it goes at once when another opens.
    fn close_other_menus(&mut self, open: Tab, cx: &mut Context<Self>) {
        for tab in Tab::ALL.into_iter().filter(|&tab| tab != open) {
            self.menu_closings[tab.index()] += 1;
        }
        cx.notify();
    }

    /// A tab, and the menu of its pages while the pointer is on it.
    fn tab_button(&self, tab: Tab, current: Route, cx: &mut Context<Self>) -> AnyElement {
        let button = tab_label(tab, current).on_click(cx.listener(move |this, _, _, cx| {
            this.clicked_tab = Some(tab);
            cx.notify();
            AppState::open_tab(tab, cx);
        }));
        if self.clicked_tab != Some(tab) {
            let closings = self.menu_closings[tab.index()];
            let shell = cx.entity().downgrade();
            let on_open = move |open: &bool, _: &mut Window, cx: &mut App| {
                if *open {
                    shell
                        .update(cx, |this, cx| this.close_other_menus(tab, cx))
                        .ok();
                }
            };
            return tab_menu(tab, current, closings, button)
                .on_open_change(on_open)
                .into_any_element();
        }
        button
            .on_hover(cx.listener(|this, is_over: &bool, _, cx| {
                if !is_over {
                    this.clicked_tab = None;
                    cx.notify();
                }
            }))
            .into_any_element()
    }
}

fn tab_label(tab: Tab, current: Route) -> Stateful<Div> {
    let active = current.tab() == Some(tab);
    h_flex()
        .id(tab.label())
        .relative()
        .h(TITLE_BAR_HEIGHT)
        .px_3()
        .cursor_pointer()
        .text_base()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(if active { theme::STRONG } else { theme::MUTED }))
        .hover(|this| this.text_color(color(theme::STRONG)))
        .child(tab.label())
        .when(active, |this| {
            this.child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_2()
                    .right_2()
                    .h(px(3.))
                    .rounded_t(px(3.))
                    .bg(color(theme::PRIMARY)),
            )
        })
}

fn tab_menu(tab: Tab, current: Route, closings: u32, button: Stateful<Div>) -> HoverCard {
    // Named after the page as well: choosing one starts a new card, which is closed. The same for
    // the closings, when another menu opens.
    HoverCard::new(SharedString::from(format!(
        "menu-{tab:?}-{current:?}-{closings}"
    )))
    .anchor(Anchor::TopLeft)
    .open_delay(Duration::ZERO)
    .close_delay(MENU_CLOSE_DELAY)
    .top(MENU_OFFSET)
    .p_1()
    .min_w(px(200.))
    .trigger(button)
    .content(move |_, _, _| {
        v_flex().children(tab.pages().iter().map(|&(label, page)| {
            let selected = page == current;
            h_flex()
                .id(label)
                .h(px(34.))
                .px_3()
                .gap_2p5()
                .rounded(theme::RADIUS_SM)
                .cursor_pointer()
                .text_sm()
                .text_color(color(if selected { theme::STRONG } else { theme::TEXT }))
                // White text alone would not tell the current page in a theme without colour.
                .when(selected, |this| this.bg(color(theme::SELECTED)))
                .hover(|this| {
                    this.bg(color(theme::RAISED))
                        .text_color(color(theme::STRONG))
                })
                .on_click(move |_, _, cx| AppState::navigate(page, cx))
                .child(page_icon(page).size_4().text_color(color(if selected {
                    theme::ACCENT
                } else {
                    theme::MUTED
                })))
                .child(label)
        }))
    })
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        images::begin_frame(cx);
        // GPUI moves the focus only to an element that tracks it, so without this a click on
        // empty space leaves the search bar focused.
        v_flex()
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(color(theme::BACKGROUND))
            .text_color(color(theme::TEXT))
            // The side buttons of the mouse, as in a browser.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                |_, window, cx| {
                    if !window.has_active_dialog(cx) {
                        AppState::back(cx);
                    }
                },
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                |_, window, cx| {
                    if !window.has_active_dialog(cx) {
                        AppState::forward(cx);
                    }
                },
            )
            .child(self.title_bar(window, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.sidebar.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(self.content(window, cx)),
                    ),
            )
            .child(download_bar::render(cx))
    }
}
