//! Window frame: the tabs at the top, the sidebar of the current one, its page and the bar at the
//! foot.

use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Selectable as _, Sizable as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, Store};

use crate::{
    images,
    nav::{Owned, Route, Tab},
    owned::{self, Resolved},
    state::{AppState, Phase, notify_error},
    theme::{self, TypeScale as _, color},
    toast, update,
    views::{
        diary::DiaryView,
        download_bar,
        downloads::DownloadsView,
        game_page, page_head,
        platforms::PlatformView,
        settings::SettingsView,
        shop::ShopView,
        sidebar::{self, Sidebar},
        tiles,
        wishlist::WishlistView,
    },
    widgets::{ICON_BUTTON, REFRESH_TURN, Shape, empty_state, icon_only, refresh_button},
};

const TITLE_BAR_HEIGHT: Pixels = px(40.);
/// Narrower, the name of the app gives its place to the tabs.
const ROOMY_WINDOW: Pixels = px(1180.);
/// How long the window is out of sight, in the notification area or minimised, before its images
/// leave the memory. One that comes back at once keeps them.
const UNSEEN_FOR: Duration = Duration::from_secs(10);

/// Width of a screen beside the sidebar. The screens lay themselves out from it.
pub fn page_width(window: &Window) -> Pixels {
    window.viewport_size().width - sidebar::WIDTH
}

/// Width of the page of a game, which has the whole window where there is no sidebar.
pub fn game_page_width(window: &Window, cx: &App) -> Pixels {
    match AppState::get(cx).route.tab() {
        Some(tab) if !tab.has_sidebar() => window.viewport_size().width,
        _ => page_width(window),
    }
}

/// Drawn at [`LOGO_SIZE`], one pixel of the logo for each of the screen.
static LOGO: LazyLock<Arc<Image>> = LazyLock::new(|| {
    let svg = include_bytes!("../assets/logo_24.svg").to_vec();
    Arc::new(Image::from_bytes(ImageFormat::Svg, svg))
});

const LOGO_SIZE: Pixels = px(24.);

pub struct Shell {
    /// Takes the focus on a click outside any field, so the field lets go of it.
    focus_handle: FocusHandle,
    sidebar: Entity<Sidebar>,
    diary: Entity<DiaryView>,
    downloads: Entity<DownloadsView>,
    /// In the order of [`Store::ALL`].
    shops: [Entity<ShopView>; Store::ALL.len()],
    wishlist: Entity<WishlistView>,
    steam: Entity<PlatformView>,
    playstation: Entity<PlatformView>,
    vndb: Entity<PlatformView>,
    jast: Entity<PlatformView>,
    settings: Entity<SettingsView>,
    /// The user asked to reload the catalogue and the answer has not arrived.
    reloading: bool,
    /// The wait before the images go, while nobody sees the window. Dropping it keeps them.
    unseen: Option<Task<()>>,
    _visibility_changed: Subscription,
    _state_changed: Subscription,
    _shortcuts: Subscription,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let shortcuts = cx.observe_keystrokes(move |_, event, window, cx| {
            if window.has_active_dialog(cx) {
                return;
            }
            let key = &event.keystroke;
            match key.key.as_str() {
                "left" if key.modifiers.alt => AppState::back(cx),
                "right" if key.modifiers.alt => AppState::forward(cx),
                _ => {}
            }
        });
        let shell = cx.entity().downgrade();
        let visibility_changed = window.observe_window_visibility(move |visibility, _, cx| {
            let unseen = !visibility.is_visible();
            shell
                .update(cx, |this, cx| {
                    this.unseen = unseen.then(|| Self::release_images(cx));
                })
                .ok();
        });
        Self {
            focus_handle: cx.focus_handle(),
            sidebar: cx.new(|cx| Sidebar::new(window, cx)),
            diary: cx.new(|cx| DiaryView::new(window, cx)),
            downloads: cx.new(|_| DownloadsView::new()),
            shops: Store::ALL.map(|store| cx.new(|_| ShopView::new(store))),
            wishlist: cx.new(|cx| WishlistView::new(window, cx)),
            steam: cx.new(|cx| PlatformView::new(Platform::Steam, window, cx)),
            playstation: cx.new(|cx| PlatformView::new(Platform::Playstation, window, cx)),
            vndb: cx.new(|cx| PlatformView::new(Platform::Vndb, window, cx)),
            jast: cx.new(|cx| PlatformView::new(Platform::Jast, window, cx)),
            settings: cx.new(|cx| SettingsView::new(window, cx)),
            _state_changed: cx.observe_in(&AppState::global(cx), window, |_, _, _, cx| {
                // Every screen reads the state while rendering, so redraw them all.
                cx.refresh_windows();
            }),
            reloading: false,
            unseen: None,
            _visibility_changed: visibility_changed,
            _shortcuts: shortcuts,
        }
    }

    /// The app spends most of its time hidden beside a game, which has a better use for the memory.
    fn release_images(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(UNSEEN_FOR).await;
            cx.update(images::release_all);
        })
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let route = state.route;
        let tabs: Vec<Tab> = (Tab::NAMED.into_iter())
            .filter(|tab| state.is_tab_on(*tab))
            .collect();
        let (can_go_back, can_go_forward) =
            (state.history.can_go_back(), state.history.can_go_forward());
        let is_roomy = window.viewport_size().width >= ROOMY_WINDOW;
        // Without `occlude`, Windows takes the clicks as window dragging.
        let brand = h_flex()
            .id("brand")
            .occlude()
            .flex_none()
            .pl_4()
            .pr_2()
            .gap_2p5()
            .cursor_pointer()
            .on_click(|_, _, cx| AppState::navigate(Route::Catalogue, cx))
            .child(img(LOGO.clone()).size(LOGO_SIZE))
            .when(is_roomy && !state.config.hide_app_name, |this| {
                this.child(
                    div()
                        .text_step(theme::SECTION)
                        .font_weight(FontWeight::BOLD)
                        .text_color(color(theme::STRONG))
                        .child("Uroboros"),
                )
            });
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
        let accounts = icon_only(
            Button::new("accounts")
                .ghost()
                .selected(route.tab() == Some(Tab::Accounts)),
            IconName::CircleUser,
            ICON_BUTTON,
        )
        .tooltip("Contas")
        .on_click(|_, _, cx| AppState::open_tab(Tab::Accounts, cx));
        // In the title bar, with the arrows and the gear: bare as they are.
        let reload = refresh_button(Button::new("reload").small(), self.reloading, ICON_BUTTON)
            .ghost()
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
                    .children(tabs.into_iter().map(|tab| tab_button(tab, route))),
            )
            // Empty: what drags the window.
            .child(div().flex_1())
            .child(
                h_flex()
                    .occlude()
                    .flex_none()
                    .pr_2()
                    .gap_2()
                    .children(update::ready_button(cx))
                    .child(reload)
                    .child(accounts)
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
            Phase::Loading => match route.tab() {
                Some(Tab::Diary) => {
                    page_head::skeleton(true, Shape::Portrait, window).into_any_element()
                }
                Some(Tab::Wishes) => {
                    page_head::skeleton(false, Shape::Tall, window).into_any_element()
                }
                _ => tiles::skeleton(window).into_any_element(),
            },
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
                // Only while the library has no game to open on.
                Route::Home => empty_state(
                    IconName::Gamepad2,
                    "Nenhum jogo na Biblioteca",
                    "Os jogos das contas Steam e JAST Store aparecem aqui depois de sincronizar. Os \
                     outros entram por Adicionar jogo ao PC, na barra de baixo.",
                )
                .size_full()
                .into_any_element(),
                Route::Catalogue | Route::Shelf(_) => self.diary.clone().into_any_element(),
                Route::Owned(owned) => self.owned_page(owned, window, cx),
                Route::Downloads => self.downloads.clone().into_any_element(),
                Route::Shop(store) => self.shops[store as usize].clone().into_any_element(),
                Route::Wishlist(_) => self.wishlist.clone().into_any_element(),
                Route::Platform(Platform::Steam) => self.steam.clone().into_any_element(),
                Route::Platform(Platform::Vndb) => self.vndb.clone().into_any_element(),
                Route::Platform(Platform::Jast) => self.jast.clone().into_any_element(),
                Route::Platform(Platform::Playstation) => {
                    self.playstation.clone().into_any_element()
                }
                Route::Settings => self.settings.clone().into_any_element(),
                Route::Game(id) | Route::Wished(id) => game_page::render(id, window, cx),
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

fn tab_button(tab: Tab, current: Route) -> Stateful<Div> {
    let active = current.tab() == Some(tab);
    h_flex()
        .id(tab.label())
        .relative()
        .h(TITLE_BAR_HEIGHT)
        .px_3()
        .cursor_pointer()
        .text_step(theme::BODY)
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(color(if active { theme::STRONG } else { theme::MUTED }))
        .hover(|this| this.text_color(color(theme::STRONG)))
        .on_click(move |_, _, cx| AppState::open_tab(tab, cx))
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

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        images::begin_frame(cx);
        // GPUI moves the focus only to an element that tracks it, so without this a click on
        // empty space leaves the field focused.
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
