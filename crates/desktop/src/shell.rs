//! Window frame: the tabs at the top, the sidebar of the current one and its page.

use crate::widgets::Button;
use std::{
    sync::{Arc, LazyLock},
    time::Duration,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, TITLE_BAR_HEIGHT as WINDOW_BUTTON, TitleBar,
    WindowExt as _, button::ButtonVariants as _, h_flex, v_flex, window_corner_radii,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameStatus, Platform};

use crate::{
    images,
    nav::{Route, Tab},
    state::{AppState, Phase, notify_error},
    theme::{self, TypeScale as _, color},
    toast, update,
    views::{
        add_game::AddGame,
        diary::DiaryView,
        friends, game_box, game_page, page_head,
        platforms::PlatformView,
        settings::SettingsView,
        sidebar::{self, Sidebar},
        tiles,
        wishlist::WishlistView,
    },
    widgets::{
        Glassy as _, REFRESH_TURN, Shape, bar_button, bar_icons, bar_reload_button, empty_state,
        icon_only, pressed, sheen,
    },
};

pub const TITLE_BAR_HEIGHT: Pixels = px(40.);
/// Narrower, the name of the app gives its place to the tabs.
const ROOMY_WINDOW: Pixels = px(1180.);
/// Before the logo. On a Mac, where the app only runs to be worked on, the buttons of the window
/// are there.
const BRAND_INSET: Pixels = if cfg!(target_os = "macos") {
    px(84.)
} else {
    px(16.)
};
/// How long the window is out of sight, minimised or behind another, before its images leave the
/// memory. One that comes back at once keeps them.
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
    wishlist: Entity<WishlistView>,
    steam: Entity<PlatformView>,
    playstation: Entity<PlatformView>,
    vndb: Entity<PlatformView>,
    settings: Entity<SettingsView>,
    /// The user asked to reload the catalogue and the answer has not arrived.
    reloading: bool,
    /// The wait before the images go, while nobody sees the window. Dropping it keeps them.
    unseen: Option<Task<()>>,
    _visibility_changed: Subscription,
    _state_changed: Subscription,
    _shortcuts: Subscription,
}

fn navigation_blocked(window: &mut Window, cx: &mut App) -> bool {
    window.has_active_dialog(cx) || game_box::is_open(window, cx)
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let main = window.window_handle().window_id();
        let shortcuts = cx.observe_keystrokes(move |_, event, window, cx| {
            if window.window_handle().window_id() != main || navigation_blocked(window, cx) {
                return;
            }
            let key = &event.keystroke;
            match key.key.as_str() {
                // A menu handles its own Escape. Dialog actions are also
                // observed here after closing, so only take an unbound key.
                "escape"
                    if event.action.is_none()
                        && key.modifiers == Modifiers::default()
                        && matches!(AppState::get(cx).route, Route::Game(_) | Route::Wished(_)) =>
                {
                    AppState::back(cx);
                }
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
            sidebar: cx.new(|_| Sidebar::default()),
            diary: cx.new(|cx| DiaryView::new(window, cx)),
            wishlist: cx.new(|cx| WishlistView::new(window, cx)),
            steam: cx.new(|cx| PlatformView::new(Platform::Steam, window, cx)),
            playstation: cx.new(|cx| PlatformView::new(Platform::Playstation, window, cx)),
            vndb: cx.new(|cx| PlatformView::new(Platform::Vndb, window, cx)),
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

    /// A window nobody looks at has no use for the covers in memory, and whatever is in front does.
    fn release_images(cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(UNSEEN_FOR).await;
            cx.update(images::release_all);
        })
    }

    fn title_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let route = state.route;
        let (can_go_back, can_go_forward) =
            (state.history.can_go_back(), state.history.can_go_forward());
        let is_roomy = window.viewport_size().width >= ROOMY_WINDOW;
        // Without `occlude`, Windows takes the clicks as window dragging.
        let brand = h_flex()
            .id("brand")
            .occlude()
            .flex_none()
            .pl(BRAND_INSET)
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
                .tooltip(if matches!(route, Route::Game(_) | Route::Wished(_)) {
                    "Voltar (Esc ou Alt ←)"
                } else {
                    "Voltar (Alt ←)"
                })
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
        let settings = bar_button("settings", bar_icons::SETTINGS)
            .glassy_open(route == Route::Settings)
            .tooltip("Configurações")
            .on_click(|_, _, cx| AppState::navigate(Route::Settings, cx));
        let accounts = bar_button("accounts", bar_icons::ACCOUNTS)
            .glassy_open(route.tab() == Some(Tab::Accounts))
            .tooltip("Contas")
            .on_click(|_, _, cx| AppState::open_tab(Tab::Accounts, cx));
        let add = (state.phase == Phase::Ready).then(|| {
            let wishes = route.tab() == Some(Tab::Wishes);
            bar_button("add-game", bar_icons::ADD)
                .tooltip(if wishes {
                    "Adicionar à Wishlist"
                } else {
                    "Adicionar ao Backlog"
                })
                .on_click(move |_, window, cx| add_game(wishes, window, cx))
        });
        let reload = bar_reload_button(self.reloading)
            .tooltip("Recarregar o catálogo")
            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx)));
        TitleBar::new()
            .window_controls(false)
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
                    .children(Tab::NAMED.map(|tab| tab_button(tab, route)))
                    .map(|row| {
                        crate::widgets::controls::indicator(
                            row,
                            "sections",
                            Tab::NAMED.iter().position(|t| Some(*t) == route.tab()),
                            true,
                        )
                    }),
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
                    .children(add)
                    .children(friends::open_button(cx))
                    .child(accounts)
                    .child(settings),
            )
            .children(window_buttons(window, cx))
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
                Some(Tab::Profile) => {
                    crate::views::insights::loading(window, cx).into_any_element()
                }
                Some(Tab::Diary) => page_head::skeleton(
                    Some(crate::views::diary::summary(cx)),
                    Shape::Portrait,
                    window,
                )
                .into_any_element(),
                Some(Tab::Wishes) => {
                    page_head::skeleton(None, Shape::Tall, window).into_any_element()
                }
                _ => tiles::skeleton(window).into_any_element(),
            },
            Phase::Failed(message) => {
                empty_state(IconName::ServerOff, "Catálogo indisponível", message)
                    .child(
                        Button::new("retry")
                            .accented()
                            .label("Tentar de novo")
                            .loading(self.reloading)
                            .on_click(cx.listener(|this, _, window, cx| this.reload(window, cx))),
                    )
                    .into_any_element()
            }
            Phase::Ready => match route {
                Route::Profile => crate::views::insights::render(window, cx),
                Route::Catalogue | Route::Shelf(_) => self.diary.clone().into_any_element(),
                Route::Wishlist(_) => self.wishlist.clone().into_any_element(),
                Route::Platform(Platform::Steam) => self.steam.clone().into_any_element(),
                Route::Platform(Platform::Vndb) => self.vndb.clone().into_any_element(),
                Route::Platform(Platform::Playstation) => {
                    self.playstation.clone().into_any_element()
                }
                Route::Settings => self.settings.clone().into_any_element(),
                Route::Game(id) | Route::Wished(id) => game_page::render(id, window, cx),
            },
        }
    }
}

/// Adds a game to what the tab shows: to the wishes, or to the shelf of the diary in sight, when a
/// game can be added there. The accounts bring their games by themselves, so elsewhere it is the
/// diary.
fn add_game(wishes: bool, window: &mut Window, cx: &mut App) {
    let status = if wishes {
        GameStatus::Wishlist
    } else {
        let shelf = match AppState::get(cx).route {
            Route::Shelf(shelf) => shelf.status(),
            _ => None,
        };
        shelf.unwrap_or(GameStatus::Backlog)
    };
    AddGame::open(status, window, cx);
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
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        images::begin_frame(cx);
        let route = AppState::get(cx).route;
        let (last, t) = crate::motion::changed("route", route, crate::motion::PAGE, window, cx);
        let same_page = last.is_some_and(|old| {
            old.tab() == route.tab()
                && !matches!(old, Route::Game(_) | Route::Wished(_))
                && !matches!(route, Route::Game(_) | Route::Wished(_))
        });
        let back = last
            .is_some_and(|old| matches!(old, Route::Game(_) | Route::Wished(_) | Route::Settings));
        let t = if same_page { 1. } else { t };
        let shift = crate::motion::distance(cx, if back { -18. } else { 18. }) * (1. - t);
        // GPUI moves the focus only to an element that tracks it, so without this a click on
        // empty space leaves the field focused.
        v_flex()
            .track_focus(&self.focus_handle)
            .relative()
            .size_full()
            .bg(color(theme::BACKGROUND))
            .text_color(color(theme::TEXT))
            // The side buttons of the mouse, as in a browser.
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                |_, window, cx| {
                    if !navigation_blocked(window, cx) {
                        AppState::back(cx);
                    }
                },
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                |_, window, cx| {
                    if !navigation_blocked(window, cx) {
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
                    .relative()
                    .overflow_hidden()
                    .child(self.sidebar.clone())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .left(shift)
                            .opacity(t)
                            .child(self.content(window, cx)),
                    )
                    .children(tiles::flight(last, t, window, cx)),
            )
            .children(theme_wave(window))
    }
}

/// The wave of a new theme: a disc of its colour that grows from where it was chosen until it
/// covers the farthest corner, fading as it goes. It takes no clicks.
fn theme_wave(window: &mut Window) -> Option<Div> {
    let wave = theme::wave()?;
    window.request_animation_frame();
    let size = window.viewport_size();
    let (x, y) = (wave.origin.x, wave.origin.y);
    let far = |near: Pixels, whole: Pixels| near.max(whole - near) / px(1.);
    let (dx, dy) = (far(x, size.width), far(y, size.height));
    let radius = px(dx.hypot(dy) * wave.progress);
    Some(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .left(x - radius)
                    .top(y - radius)
                    .size(radius * 2.)
                    .rounded_full()
                    .border_2()
                    .border_color(wave.ring)
                    .bg(wave.fill),
            ),
    )
}

/// The buttons of the window, on Windows. The kit's close button turns red under the pointer; these
/// three are the same as the rest of the bar.
fn window_buttons(window: &Window, cx: &App) -> Option<Div> {
    if !cfg!(target_os = "windows") {
        return None;
    }
    let corner = window_corner_radii(window, cx).top_right;
    let maximize = match window.is_maximized() {
        true => IconName::WindowRestore,
        false => IconName::WindowMaximize,
    };
    Some(
        h_flex()
            // Above the area that drags the window, which would take the press otherwise.
            .occlude()
            .flex_none()
            .h_full()
            .child(window_button(
                "minimize",
                IconName::WindowMinimize,
                WindowControlArea::Min,
            ))
            .child(window_button("maximize", maximize, WindowControlArea::Max))
            .child(
                window_button("close", IconName::WindowClose, WindowControlArea::Close)
                    .rounded_tr(corner),
            ),
    )
}

/// Windows itself answers the pointer over the area, which gives snapping its menu on maximize.
fn window_button(id: &'static str, icon: IconName, area: WindowControlArea) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .w(WINDOW_BUTTON)
        .h_full()
        .items_center()
        .justify_center()
        .text_color(color(theme::TEXT))
        .hover(|style| style.bg(sheen()))
        .active(|style| style.bg(pressed()))
        .window_control_area(area)
        .child(Icon::new(icon).small())
}
